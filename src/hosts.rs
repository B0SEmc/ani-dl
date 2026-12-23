//! The hosts of the videos: finds the best quality among the players of an
//! episode.
//!
//! `yt-dlp` reads some of them by itself. For the others, the address of the
//! video is written in the page of the player.

use crate::process::{CancelToken, own_group};
use crate::sources::{USER_AGENT, Video, anime_sama, get_page, host_of, voir_anime};
use anyhow::{Context, Result, bail};
use regex::Regex;
use reqwest::blocking::{Client, Response};
use reqwest::header::{CONTENT_TYPE, RANGE, REFERER};
use std::cmp::Reverse;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::LazyLock;
use std::sync::mpsc::{self, RecvTimeoutError};
use std::thread;
use std::time::{Duration, Instant};

/// Good enough to stop looking.
const FULL_HD: u32 = 1080;
/// Once a player works, time left to the others to do better.
const PATIENCE: Duration = Duration::from_secs(8);
const POLL: Duration = Duration::from_millis(100);
/// A player page is much smaller: never load a whole video by mistake.
const MAX_PAGE: u64 = 4 << 20;
/// Start of a video, where its size is usually written.
const MP4_HEAD: u64 = 64 << 10;

/// A video ready to be read.
#[derive(Debug, Clone, PartialEq)]
pub struct Stream {
    pub url: String,
    pub referer: Option<String>,
    /// Lines of the picture, when known.
    pub height: Option<u32>,
    /// The address is a page, that `yt-dlp` can read.
    pub page: bool,
    /// Host and quality: the same ones give the same file.
    pub player: String,
}

const YTDLP_HOSTS: &[&str] = &[
    "sibnet.ru",
    "mail.ru",
    "vk.com",
    "vkvideo.ru",
    "ok.ru",
    "dailymotion.com",
    "youtube.com",
    "player.vimeo.com",
    "drive.google.com",
];

const SCRAPED_HOSTS: &[&str] = &[
    "vidmoly.to",
    "vidmoly.net",
    "vidmoly.biz",
    "vidmoly.me",
    "ansembed.net",
    "voembed.net",
    "sendvid.com",
    "uqload.vc",
    "uqload.to",
    "uqload.io",
    "uqload.com",
];

const STREAMTAPE_HOSTS: &[&str] = &[
    "streamtape.com",
    "streamtape.net",
    "streamtape.to",
    "streamtape.xyz",
    "streamta.pe",
    "strtape.cloud",
];

fn host_matches(host: &str, list: &[&str]) -> bool {
    list.iter().any(|known| {
        host.strip_suffix(known)
            .is_some_and(|sub| sub.is_empty() || sub.ends_with('.'))
    })
}

/// Is this player on a host the app knows how to read?
pub fn is_known(url: &str) -> bool {
    is_known_host(&host_of(url))
}

pub fn is_known_host(host: &str) -> bool {
    [YTDLP_HOSTS, SCRAPED_HOSTS, STREAMTAPE_HOSTS]
        .iter()
        .any(|list| host_matches(host, list))
}

static CLIENT: LazyLock<Client> = LazyLock::new(|| {
    Client::builder()
        .user_agent(USER_AGENT)
        .timeout(Duration::from_secs(20))
        .build()
        .expect("http client")
});

fn re(pattern: &str) -> Regex {
    Regex::new(pattern).expect("valid regex")
}

/// Best stream among the players of a video. They are all asked at once.
pub fn best_stream(ytdlp: &Path, video: &Video, cancel: &CancelToken) -> Result<Stream> {
    let mut players = video.players.clone();
    if let Some(page) = &video.page {
        if !video.links.is_empty() {
            match anime_sama::open_links(page, &video.links, cancel) {
                Ok(found) => players.extend(found),
                Err(e) if players.is_empty() => return Err(e),
                Err(_) => {}
            }
        } else if players.is_empty() {
            players = voir_anime::parse_players(&get_page(&CLIENT, page)?, page);
        }
    }
    players.sort_by_key(|url| !is_known(url));
    best_of(ytdlp, players, video.page.as_deref(), PATIENCE, cancel)
}

fn best_of(
    ytdlp: &Path,
    players: Vec<String>,
    page: Option<&str>,
    patience: Duration,
    cancel: &CancelToken,
) -> Result<Stream> {
    if players.is_empty() {
        bail!("Aucun lecteur disponible pour cet épisode");
    }
    let start = Instant::now();
    let (sender, receiver) = mpsc::channel();
    for (rank, player) in players.into_iter().enumerate() {
        let (sender, ytdlp) = (sender.clone(), PathBuf::from(ytdlp));
        let page = page.map(str::to_string);
        thread::spawn(move || {
            let host = host_of(&player);
            let result = resolve(&ytdlp, &player, page.as_deref()).map(|stream| Stream {
                player: format!("{host} {}", stream.height.unwrap_or(0)),
                ..stream
            });
            let _ = sender.send((rank, host, result));
        });
    }
    drop(sender);

    let mut found: Vec<(usize, Stream)> = vec![];
    let mut errors = vec![];
    loop {
        if cancel.is_cancelled() {
            bail!("Recherche interrompue");
        }
        match receiver.recv_timeout(POLL) {
            Ok((_, _, Ok(stream))) if stream.height >= Some(FULL_HD) => return Ok(stream),
            Ok((rank, _, Ok(stream))) => found.push((rank, stream)),
            Ok((_, host, Err(e))) => errors.push(format!("{host} : {e:#}")),
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => break,
        }
        if !found.is_empty() && start.elapsed() >= patience {
            break;
        }
    }
    // For the same quality, the order of the site.
    let best = found
        .into_iter()
        .max_by_key(|(rank, stream)| (stream.height, Reverse(*rank)));
    match best {
        Some((_, stream)) => Ok(stream),
        None => bail!("Aucun lecteur ne fonctionne ({})", errors.join(" ; ")),
    }
}

/// Find the video behind a player.
fn resolve(ytdlp: &Path, player: &str, page: Option<&str>) -> Result<Stream> {
    let host = host_of(player);
    if host_matches(&host, YTDLP_HOSTS) {
        return Ok(Stream {
            url: player.into(),
            referer: None,
            height: ytdlp_height(ytdlp, player)?,
            page: true,
            player: String::new(),
        });
    }

    let resp = get(player, page)?;
    let origin = format!("{}/", resp.url().origin().ascii_serialization());
    let direct = resp
        .headers()
        .get(CONTENT_TYPE)
        .and_then(|kind| kind.to_str().ok())
        .is_some_and(|kind| kind.starts_with("video/"));
    let url = if direct {
        Some(resp.url().to_string())
    } else {
        let body = read_text(resp, MAX_PAGE)?;
        match host_matches(&host, STREAMTAPE_HOSTS) {
            true => streamtape_url(&body),
            false => find_video_url(&body),
        }
    };
    if let Some(url) = url {
        let height = match url.contains(".m3u8") {
            true => hls_height(&url, &origin),
            false => mp4_height(&url, &origin),
        };
        return Ok(Stream {
            url,
            referer: Some(origin),
            height,
            page: false,
            player: String::new(),
        });
    }
    if is_known(player) {
        bail!("vidéo introuvable, peut-être supprimée");
    }
    // `yt-dlp` may know this host better than we do.
    Ok(Stream {
        url: player.into(),
        referer: page.map(str::to_string),
        height: None,
        page: true,
        player: String::new(),
    })
}

fn get(url: &str, referer: Option<&str>) -> Result<Response> {
    let mut request = CLIENT.get(url);
    if let Some(referer) = referer {
        request = request.header(REFERER, referer);
    }
    let resp = request.send().map_err(|e| e.without_url())?;
    if !resp.status().is_success() {
        bail!("réponse {}", resp.status());
    }
    Ok(resp)
}

fn read_text(resp: Response, limit: u64) -> Result<String> {
    let mut bytes = vec![];
    resp.take(limit).read_to_end(&mut bytes)?;
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

/// Address of the video in the page of a player.
fn find_video_url(page: &str) -> Option<String> {
    static PATTERNS: LazyLock<Vec<Regex>> = LazyLock::new(|| {
        vec![
            re(r#"file\s*:\s*["']([^"']+\.m3u8[^"']*)["']"#),
            re(r#"file\s*:\s*["']([^"']+\.mp4[^"']*)["']"#),
            re(r#"sources\s*:\s*\[\s*["']([^"']+)["']"#),
            re(r#"<source[^>]+src=["']([^"']+)["']"#),
            re(
                r#"<meta[^>]+property=["']og:video(?::secure_url)?["'][^>]+content=["']([^"']+)["']"#,
            ),
        ]
    });
    PATTERNS.iter().find_map(|pattern| {
        let url = pattern.captures(page)?[1].replace("\\/", "/");
        match url.strip_prefix("//") {
            Some(rest) => Some(format!("https://{rest}")),
            None => Some(url).filter(|url| url.starts_with("http")),
        }
    })
}

/// Streamtape writes the address in two pieces, put together by the page.
fn streamtape_url(page: &str) -> Option<String> {
    static LINK: LazyLock<Regex> = LazyLock::new(|| {
        re(
            r#"getElementById\(['"](bot|robot)link['"]\)\.innerHTML\s*=\s*['"]([^'"]*)['"]\s*\+\s*(?:''\s*\+\s*)?\(['"]([^'"]*)['"]\)((?:\.substring\(\d+\))*)"#,
        )
    });
    static SKIP: LazyLock<Regex> = LazyLock::new(|| re(r"\d+"));

    let link = LINK.captures_iter(page).max_by_key(|c| &c[1] == "bot")?;
    let skipped: usize = SKIP
        .find_iter(&link[4])
        .filter_map(|n| n.as_str().parse::<usize>().ok())
        .sum();
    let tail: String = link[3].chars().skip(skipped).collect();
    Some(format!("https:{}{tail}&stream=1", &link[2]))
}

/// Best quality offered by a playlist.
fn hls_height(url: &str, referer: &str) -> Option<u32> {
    static RESOLUTION: LazyLock<Regex> = LazyLock::new(|| re(r"RESOLUTION=\d+x(\d+)"));
    let playlist = read_text(get(url, Some(referer)).ok()?, MAX_PAGE).ok()?;
    RESOLUTION
        .captures_iter(&playlist)
        .filter_map(|c| c[1].parse().ok())
        .max()
}

fn mp4_height(url: &str, referer: &str) -> Option<u32> {
    let resp = CLIENT
        .get(url)
        .header(RANGE, format!("bytes=0-{}", MP4_HEAD - 1))
        .header(REFERER, referer)
        .send()
        .ok()?
        .error_for_status()
        .ok()?;
    // The range is only a wish: some hosts send everything.
    let mut head = vec![];
    resp.take(MP4_HEAD).read_to_end(&mut head).ok()?;
    track_heights(&head).max()
}

/// Height of each track: last field of the `tkhd` boxes.
fn track_heights(mp4: &[u8]) -> impl Iterator<Item = u32> + '_ {
    mp4.windows(4)
        .enumerate()
        .filter(|(_, name)| *name == b"tkhd")
        .filter_map(|(at, _)| {
            let start = at.checked_sub(4)?;
            let size = u32::from_be_bytes(mp4.get(start..at)?.try_into().ok()?) as usize;
            let end = start.checked_add(size)?;
            let height = u32::from_be_bytes(mp4.get(end.checked_sub(4)?..end)?.try_into().ok()?);
            Some(height >> 16).filter(|height| *height > 0)
        })
}

fn ytdlp_height(program: &Path, url: &str) -> Result<Option<u32>> {
    let output = own_group(&mut Command::new(program))
        .args(["--no-warnings", "--no-playlist", "--skip-download"])
        .args(["--socket-timeout", "10", "--print", "height", "--", url])
        .stdin(Stdio::null())
        .output()
        .context("yt-dlp ne peut pas être lancé (vérifie avec « ani-dl doctor »)")?;
    if !output.status.success() {
        let errors = String::from_utf8_lossy(&output.stderr);
        match errors.lines().find_map(|line| line.strip_prefix("ERROR: ")) {
            Some(reason) => bail!("{reason}"),
            None => bail!("yt-dlp n'a pas pu lire la page (vérifie avec « ani-dl doctor »)"),
        }
    }
    Ok(String::from_utf8_lossy(&output.stdout).trim().parse().ok())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sources::Link;
    use crate::test_server::{Response, serve};

    fn nowhere() -> &'static Path {
        Path::new("/nulle/part")
    }

    /// A player page whose playlist offers these qualities.
    fn player(heights: &'static [u32]) -> String {
        serve(move |req| match req.path.as_str() {
            "/v.m3u8" => Response::new(
                200,
                heights
                    .iter()
                    .map(|h| format!("#EXT-X-STREAM-INF:RESOLUTION=1x{h}\n"))
                    .collect::<String>(),
            ),
            _ => {
                let host = req.header("host").unwrap();
                Response::new(200, format!("file: \"http://{host}/v.m3u8\""))
            }
        })
    }

    fn choose(players: Vec<String>, patience: Duration) -> Result<Stream> {
        best_of(nowhere(), players, None, patience, &CancelToken::default())
    }

    #[test]
    fn known_hosts_are_matched_on_the_domain() {
        assert!(is_known("https://video.sibnet.ru/shell.php?videoid=1"));
        assert!(is_known("https://sendvid.com/embed/x"));
        assert!(is_known("https://www.streamtape.com/e/x"));
        assert!(!is_known("https://evil.example/?u=sibnet.ru"));
        assert!(!is_known("https://notsibnet.ru/x"));
        assert!(!is_known("n'importe quoi"));
    }

    #[test]
    fn the_best_quality_wins() {
        let (low, high) = (player(&[360]), player(&[480, 720]));
        let stream = choose(vec![low, high.clone()], PATIENCE).unwrap();
        assert_eq!(stream.url, format!("{high}/v.m3u8"));
        assert_eq!(stream.height, Some(720));
        // Hosts refuse a video asked from elsewhere than their own page.
        assert_eq!(stream.referer, Some(format!("{high}/")));
        assert!(!stream.page);
    }

    #[test]
    fn the_order_of_the_site_decides_between_equals() {
        let (first, second) = (player(&[720]), player(&[720]));
        let stream = choose(vec![first.clone(), second], PATIENCE).unwrap();
        assert_eq!(stream.url, format!("{first}/v.m3u8"));
    }

    #[test]
    fn a_dead_player_does_not_hide_the_others() {
        let dead = serve(|_| Response::new(404, ""));
        let stream = choose(vec![dead.clone(), player(&[480])], PATIENCE).unwrap();
        assert_eq!(stream.height, Some(480));
        let error = choose(vec![dead], PATIENCE).unwrap_err().to_string();
        assert!(
            error.contains("127.0.0.1") && error.contains("404"),
            "{error}"
        );
        assert!(choose(vec![], PATIENCE).is_err());
    }

    fn slow() -> String {
        serve(|_| {
            thread::sleep(Duration::from_secs(3));
            Response::new(404, "")
        })
    }

    #[test]
    fn a_slow_player_does_not_make_the_others_wait() {
        let start = Instant::now();
        choose(vec![slow(), player(&[1080])], PATIENCE).unwrap();
        choose(vec![slow(), player(&[480])], Duration::ZERO).unwrap();
        assert!(start.elapsed() < Duration::from_secs(2));
    }

    #[test]
    fn the_search_can_be_interrupted() {
        let cancel = CancelToken::default();
        cancel.cancel();
        let start = Instant::now();
        assert!(best_of(nowhere(), vec![slow()], None, PATIENCE, &cancel).is_err());
        assert!(start.elapsed() < Duration::from_secs(1));
    }

    #[test]
    fn a_page_is_read_to_find_its_players() {
        let player = player(&[720]);
        let json = format!(r#"{{"A":"<iframe src='{player}/e'></iframe>"}}"#);
        let page = serve(move |_| Response::new(200, format!("var thisChapterSources = {json};")));
        let video = Video {
            players: vec![],
            links: vec![],
            page: Some(page),
        };
        let stream = best_stream(nowhere(), &video, &CancelToken::default()).unwrap();
        assert_eq!(stream.url, format!("{player}/v.m3u8"));
    }

    #[test]
    fn a_protected_player_is_opened_first() {
        let player = player(&[720]);
        let answer = format!(r#"{{"u":"{player}/e"}}"#);
        let base = serve(move |req| match req.path.as_str() {
            "/s/" => Response::new(200, r#"var epsJeton = "j";"#),
            "/api/lien.php?j=j&l=7" => Response::new(200, &answer),
            _ => Response::new(404, ""),
        });
        let video = Video {
            links: vec![Link {
                id: "7".into(),
                host: "uqload.vc".into(),
            }],
            page: Some(format!("{base}/s/")),
            ..Video::default()
        };
        let stream = best_stream(nowhere(), &video, &CancelToken::default()).unwrap();
        assert_eq!(stream.url, format!("{player}/v.m3u8"));
    }

    #[test]
    fn an_unknown_host_is_left_to_ytdlp() {
        let base = serve(|_| Response::new(200, "rien"));
        let stream = choose(vec![base.clone()], PATIENCE).unwrap();
        assert_eq!((stream.url, stream.page, stream.height), (base, true, None));
    }

    #[test]
    fn a_missing_ytdlp_points_to_doctor() {
        let sibnet = "https://video.sibnet.ru/1".to_string();
        let error = choose(vec![sibnet], PATIENCE).unwrap_err().to_string();
        assert!(error.contains("ani-dl doctor"), "{error}");
    }

    #[test]
    fn the_video_is_found_in_the_page_of_its_player() {
        let cases = [
            (r#"file:"https://a/x.m3u8?t=1""#, "https://a/x.m3u8?t=1"),
            (r#"sources: ["https:\/\/a\/x.mp4"]"#, "https://a/x.mp4"),
            (r#"<source type="v" src="//a/x.mp4">"#, "https://a/x.mp4"),
            (
                r#"<meta property="og:video" content="https://a/x.mp4">"#,
                "https://a/x.mp4",
            ),
        ];
        for (page, url) in cases {
            assert_eq!(find_video_url(page).as_deref(), Some(url));
        }
        assert_eq!(find_video_url(r#"file: "javascript:x.mp4""#), None);
    }

    #[test]
    fn streamtape_pieces_are_put_together() {
        let page = r#"
            document.getElementById('robotlink').innerHTML = '//faux/get?id=1' + ('xyz&token=faux').substring(3);
            document.getElementById('botlink').innerHTML = '//streamtape.com/get_v' + ('abcdideo?id=1&token=t').substring(1).substring(3);
        "#;
        assert_eq!(
            streamtape_url(page).as_deref(),
            Some("https://streamtape.com/get_video?id=1&token=t&stream=1")
        );
        assert_eq!(streamtape_url("<html>Video not found</html>"), None);
    }

    #[test]
    fn the_height_is_read_at_the_start_of_the_video() {
        let track = |height: u32| {
            let mut data = 92u32.to_be_bytes().to_vec();
            data.extend(b"tkhd");
            data.extend([0; 80]);
            data.extend((height << 16).to_be_bytes());
            data
        };
        // The sound is a track without a picture.
        let mp4 = [b"....moov".to_vec(), track(0), track(720)].concat();
        assert_eq!(track_heights(&mp4).collect::<Vec<_>>(), [720]);
        assert_eq!(track_heights(&mp4[..40]).count(), 0);
        assert_eq!(track_heights(b"\xff\xff\xff\xfftkhd").count(), 0);
        assert_eq!(track_heights(b"tkhd").count(), 0);
    }
}
