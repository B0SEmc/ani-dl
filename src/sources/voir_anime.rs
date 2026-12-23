//! voiranime: one page per season and per language, and one page per episode.

use super::{
    AnimeResult, Episode, LangProbe, SeasonInfo, Source, USER_AGENT, Video, get_page, host_of,
};
use anyhow::{Context, Result, bail};
use regex::Regex;
use reqwest::Url;
use reqwest::blocking::Client;
use scraper::{Html, Selector};
use serde::Deserialize;
use std::collections::{BTreeMap, HashSet};
use std::sync::LazyLock;
use std::time::Duration;

/// Starts the slugs of this site.
pub const MARK: &str = "voiranime:";

const ENV_URL: &str = "VOIRANIME_URL";
const KNOWN_DOMAINS: &[&str] = &["https://voiranime.cx", "https://voir-anime.to"];
const PROBE_TIMEOUT: Duration = Duration::from_secs(8);
const TIMEOUT: Duration = Duration::from_secs(20);
/// The site has no seasons: each one is an anime.
const SEASON: &str = "saison1";
/// Numbers of the episodes that have none ("12.5", "OAV"): out of reach of the
/// real ones, so that they never change when new episodes come out.
const SPECIALS: u32 = 9001;
const APOSTROPHES: [char; 2] = ['\'', '’'];

pub struct VoirAnime {
    client: Client,
    base: String,
}

#[derive(Deserialize)]
struct Hit {
    title: String,
    url: String,
    #[serde(rename = "type")]
    kind: String,
}

/// Address of the site: the one of the user, or the first that answers.
pub fn find_domain() -> Result<String> {
    if let Ok(url) = std::env::var(ENV_URL)
        && !url.trim().is_empty()
    {
        return Ok(url.trim().trim_end_matches('/').to_string());
    }
    first_alive(KNOWN_DOMAINS)
}

fn first_alive(domains: &[&str]) -> Result<String> {
    let client = Client::builder()
        .user_agent(USER_AGENT)
        .timeout(PROBE_TIMEOUT)
        .build()?;
    let mut failures = vec![];
    for domain in domains {
        match client.get(*domain).send() {
            // The site may have moved: follow it.
            Ok(resp) if resp.status().is_success() => {
                return Ok(resp.url().origin().ascii_serialization());
            }
            Ok(resp) => failures.push(format!("  - {domain} : réponse {}", resp.status())),
            Err(e) => failures.push(format!("  - {domain} : {}", e.without_url())),
        }
    }
    bail!(
        "Aucune adresse de voiranime ne répond :\n{}\n\
         → Si le site a changé de domaine : {ENV_URL}=https://nouveau-domaine ani-dl",
        failures.join("\n")
    )
}

impl VoirAnime {
    pub fn new(base: String) -> Result<Self> {
        let client = Client::builder()
            .user_agent(USER_AGENT)
            .timeout(TIMEOUT)
            .build()?;
        Ok(Self { client, base })
    }
}

impl Source for VoirAnime {
    fn search(&self, query: &str) -> Result<Vec<AnimeResult>> {
        // The site finds nothing when there is an apostrophe: ask for the
        // longest part, and sort the answers here.
        let part = query
            .split(APOSTROPHES)
            .map(str::trim)
            .max_by_key(|part| part.len())
            .unwrap_or(query);
        let wanted = query
            .contains(APOSTROPHES)
            .then(|| without_apostrophes(query));

        let host = host_of(&self.base);
        let resp = self
            .client
            .post(format!("{}/wp-admin/admin-ajax.php", self.base))
            .form(&[("action", "wp-manga-search-manga"), ("title", part)])
            .send()
            .with_context(|| format!("Impossible de contacter {host}"))?;
        if !resp.status().is_success() {
            bail!("{host} a répondu {}", resp.status());
        }
        let animes =
            parse_search(&resp.text()?).with_context(|| format!("Réponse inattendue de {host}"))?;
        let matches = |anime: &AnimeResult| {
            let wanted = wanted.as_ref();
            wanted.is_none_or(|wanted| without_apostrophes(&anime.name).contains(wanted))
        };
        Ok(animes.into_iter().filter(matches).collect())
    }

    fn get_seasons(&self, anime: &AnimeResult) -> Result<Vec<SeasonInfo>> {
        let lang = if is_french(anime) { "vf" } else { "vostfr" };
        Ok(vec![SeasonInfo {
            id: SEASON.into(),
            label: "Épisodes".into(),
            langs: vec![lang.into()],
        }])
    }

    /// The other language is another anime.
    fn probe_langs(&self, _: &AnimeResult, season: &SeasonInfo) -> Result<LangProbe> {
        Ok(LangProbe {
            langs: season.langs.clone(),
            unverified: false,
        })
    }

    fn get_episodes(&self, anime: &AnimeResult, _: &str, _: &str) -> Result<Vec<Episode>> {
        let page = self.page(anime, None);
        let html = get_page(&self.client, &page).context("Impossible de charger les épisodes")?;
        let episodes = parse_episodes(&html, &page);
        if episodes.is_empty() {
            bail!("Aucun épisode trouvé pour cet anime");
        }
        Ok(episodes)
    }

    fn page(&self, anime: &AnimeResult, _: Option<(&str, &str)>) -> String {
        let path = anime.slug.strip_prefix(MARK).unwrap_or(&anime.slug);
        format!("{}/{path}/", self.base)
    }
}

fn is_french(anime: &AnimeResult) -> bool {
    anime.slug.ends_with("-vf") || anime.name.to_uppercase().contains("(VF)")
}

fn without_apostrophes(text: &str) -> String {
    text.to_lowercase().replace(APOSTROPHES, "")
}

fn parse_search(json: &str) -> Result<Vec<AnimeResult>> {
    let answer: serde_json::Value = serde_json::from_str(json)?;
    // Nothing found: the data is an error message.
    if answer["success"] != true {
        return Ok(vec![]);
    }
    let hits: Vec<Hit> = serde_json::from_value(answer["data"].clone())?;
    Ok(hits
        .into_iter()
        .filter(|hit| hit.kind == "video")
        .filter_map(|hit| {
            let url = Url::parse(&hit.url).ok()?;
            let path = url.path().trim_matches('/');
            let mut anime = AnimeResult {
                name: decode_html(&hit.title),
                slug: format!("{MARK}{path}"),
            };
            if path.is_empty() || anime.name.is_empty() {
                return None;
            }
            // Otherwise nothing tells it from the original version.
            if is_french(&anime) && !anime.name.to_uppercase().contains("(VF)") {
                anime.name += " (VF)";
            }
            Some(anime)
        })
        .collect())
}

fn decode_html(text: &str) -> String {
    let text: String = Html::parse_fragment(text).root_element().text().collect();
    text.trim().to_string()
}

/// The page lists the latest episode first.
fn parse_episodes(html: &str, page: &str) -> Vec<Episode> {
    let links = Selector::parse("li.wp-manga-chapter > a").unwrap();
    let document = Html::parse_document(html);
    let base = Url::parse(page).ok();
    let mut found: Vec<(String, String)> = document
        .select(&links)
        .filter_map(|link| {
            let url = base.as_ref()?.join(link.value().attr("href")?).ok()?;
            let text: String = link.text().collect();
            // "Naruto - 012 VOSTFR"
            let label = text.trim().rsplit(" - ").next()?.trim();
            url.scheme()
                .starts_with("http")
                .then(|| (label.to_string(), url.to_string()))
        })
        .collect();
    found.reverse();

    let alone = found.len() == 1;
    let mut used = HashSet::new();
    let mut specials = SPECIALS..;
    let mut episodes: Vec<Episode> = found
        .into_iter()
        .filter_map(|(label, url)| {
            let first = label.split_whitespace().next().unwrap_or_default();
            let number = first
                .parse()
                .ok()
                .filter(|number| *number < SPECIALS && used.insert(*number));
            let (number, label) = match number {
                Some(number) => (number, None),
                // A film.
                None if alone => (1, None),
                None => (specials.next()?, Some(label)),
            };
            Some(Episode {
                number,
                label,
                video: Video {
                    players: vec![],
                    links: vec![],
                    page: Some(url),
                },
            })
        })
        .collect();
    episodes.sort_by_key(|episode| episode.number);
    episodes
}

/// Players listed by the page of an episode.
pub fn parse_players(html: &str, page: &str) -> Vec<String> {
    static SOURCES: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"thisChapterSources\s*=\s*(\{.*?\})\s*;").unwrap());
    static ADDRESS: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r#"src=["']([^"']+)["']"#).unwrap());

    let sources: BTreeMap<String, String> = SOURCES
        .captures(html)
        .and_then(|found| serde_json::from_str(&found[1]).ok())
        .unwrap_or_default();
    let base = Url::parse(page).ok();
    sources
        .values()
        .filter_map(|iframe| {
            let address = decode_html(&ADDRESS.captures(iframe)?[1]);
            let url = base.as_ref()?.join(&address).ok()?;
            url.scheme().starts_with("http").then(|| url.to_string())
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_server::{Response, serve};

    fn anime(path: &str, name: &str) -> AnimeResult {
        AnimeResult {
            name: name.into(),
            slug: format!("{MARK}{path}"),
        }
    }

    fn site(base: String) -> VoirAnime {
        VoirAnime::new(base).unwrap()
    }

    #[test]
    fn a_search_gives_the_videos_with_readable_names() {
        let base = serve(|req| {
            assert_eq!(req.path, "/wp-admin/admin-ajax.php");
            assert_eq!(req.body, "action=wp-manga-search-manga&title=naruto");
            Response::new(
                200,
                r#"{"success":true,"data":[
                    {"title":"Naruto &#8211; Film","url":"https:\/\/voiranime.cx\/anime\/naruto-film\/","type":"video"},
                    {"title":"Naruto","url":"https://voiranime.cx/anime/naruto-vf/","type":"video"},
                    {"title":"Naruto","url":"https://voiranime.cx/manga/naruto/","type":"text"}]}"#,
            )
        });
        assert_eq!(
            site(base).search("naruto").unwrap(),
            [
                anime("anime/naruto-film", "Naruto – Film"),
                anime("anime/naruto-vf", "Naruto (VF)"),
            ]
        );
    }

    #[test]
    fn no_result_is_not_an_error_but_a_refusal_is() {
        let none = r#"{"success":false,"data":[{"error":"not found","message":"No results"}]}"#;
        let base = serve(move |_| Response::new(200, none));
        assert_eq!(site(base).search("zzz").unwrap(), []);
        let base = serve(|_| Response::new(403, "Cloudflare"));
        let error = site(base).search("x").unwrap_err().to_string();
        assert!(error.contains("403"), "{error}");
        let base = serve(|_| Response::new(200, "<html>"));
        assert!(site(base).search("x").is_err());
    }

    #[test]
    fn an_apostrophe_does_not_hide_the_results() {
        let base = serve(|req| {
            assert!(
                req.body.ends_with("title=Attaque+des+titans"),
                "{}",
                req.body
            );
            Response::new(
                200,
                r#"{"success":true,"data":[
                    {"title":"L’attaque des titans","url":"https://v/anime/a/","type":"video"},
                    {"title":"La grande attaque des titans","url":"https://v/anime/b/","type":"video"}]}"#,
            )
        });
        let found = site(base).search("L'Attaque des titans").unwrap();
        assert_eq!(found, [anime("anime/a", "L’attaque des titans")]);
    }

    #[test]
    fn the_language_comes_from_the_page() {
        let site = site("https://v".into());
        let langs = |path, name| {
            let season = site.get_seasons(&anime(path, name)).unwrap().remove(0);
            site.probe_langs(&anime(path, name), &season).unwrap().langs
        };
        assert_eq!(langs("anime/a", "A"), ["vostfr"]);
        assert_eq!(langs("anime/a-vf", "A"), ["vf"]);
        assert_eq!(langs("anime/a-2", "A (VF)"), ["vf"]);
    }

    #[test]
    fn episodes_are_listed_from_the_first() {
        let base = serve(|req| match req.path.as_str() {
            "/anime/a/" => Response::new(
                200,
                r#"<ul><li class="wp-manga-chapter"><a href="/anime/a/a-13/"> A - 13 VOSTFR </a></li>
                <li class="wp-manga-chapter"><a href="/anime/a/a-12-5/">A - 12.5</a></li>
                <li class="wp-manga-chapter"><a href="/anime/a/a-02/">A - 02</a></li>
                <li class="wp-manga-chapter"><a href="/anime/a/oav/">A - OAV</a></li>
                <li class="wp-manga-chapter"><a href="javascript:x">A - 01</a></li></ul>"#,
            ),
            _ => Response::new(404, ""),
        });
        let episodes = site(base.clone())
            .get_episodes(&anime("anime/a", "A"), SEASON, "vostfr")
            .unwrap();
        let found: Vec<_> = episodes
            .iter()
            .map(|e| (e.number, e.label.as_deref(), e.video.address()))
            .collect();
        let url = |end: &str| format!("{base}/anime/a/{end}/");
        assert_eq!(
            found,
            [
                (2, None, &*url("a-02")),
                (13, None, &*url("a-13")),
                (9001, Some("OAV"), &*url("oav")),
                (9002, Some("12.5"), &*url("a-12-5")),
            ]
        );
    }

    #[test]
    fn a_film_is_the_first_episode() {
        let html = r#"<li class="wp-manga-chapter"><a href="/f/">Le film - Film</a></li>"#;
        let episodes = parse_episodes(html, "https://v/anime/f/");
        assert_eq!((episodes[0].number, &episodes[0].label), (1, &None));
    }

    #[test]
    fn the_players_are_read_in_the_page_of_the_episode() {
        let html = r#"<script>var thisChapterSources = {"LECTEUR 1":"<iframe src=\"\/\/vidmoly.to\/e?a=1&amp;b=2\"><\/iframe>","LECTEUR 2":"<iframe src='https://sendvid.com/x'></iframe>","LECTEUR 3":""};</script>"#;
        assert_eq!(
            parse_players(html, "https://v/anime/a/1/"),
            ["https://vidmoly.to/e?a=1&b=2", "https://sendvid.com/x"]
        );
        assert!(parse_players("<html>", "https://v/").is_empty());
    }

    #[test]
    fn the_site_is_followed_when_it_moves() {
        let new = serve(|_| Response::new(200, ""));
        let to = format!("{new}/accueil");
        let old = serve(move |_| Response::redirect(&to));
        let dead = serve(|_| Response::new(503, ""));
        assert_eq!(first_alive(&[&dead, &old]).unwrap(), new);
        let error = first_alive(&[&dead]).unwrap_err().to_string();
        assert!(error.contains("503") && error.contains(ENV_URL), "{error}");
    }
}
