use crate::cloudflare::{self, CF_HELP, CfStore};
use anyhow::{Context, Result, anyhow, bail};
use regex::Regex;
use reqwest::StatusCode;
use reqwest::blocking::{Client, Response};
use reqwest::header::REFERER;
use scraper::{Html, Selector};
use serde::de::DeserializeOwned;
use serde_json::Value;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::LazyLock;
use std::thread;
use std::time::Duration;

use super::{AnimeResult, Episode, LangProbe, Link, SeasonInfo, Source, Video, host_of};
use crate::hosts;
use crate::process::CancelToken;

const SEARCH_PATH: &str = "/template-php/defaut/fetch.php";
const LINK_PATH: &str = "/api/lien.php";
/// Before asking for a link again.
const PAUSE: Duration = Duration::from_secs(1);

/// Turn an HTTP error status into an explicit error, so that an error page is
/// never parsed as if it were the expected content.
fn check_status(resp: Response) -> Result<String> {
    let status = resp.status();
    let url = resp.url().clone();
    let headers = resp.headers().clone();
    let body = resp.text()?;
    if status.is_success() {
        if cloudflare::is_blocked_body(status, &body) {
            bail!(
                "accès refusé par le site ({}, protection BotBlocker)\n{CF_HELP}",
                status.as_u16()
            );
        }
        return Ok(body);
    }
    if cloudflare::is_blocked(status, &headers, &body) {
        bail!(
            "accès refusé par le site ({}, protection Cloudflare)\n{CF_HELP}",
            status.as_u16()
        );
    }
    bail!("le site a répondu {status} pour {url}");
}

fn get_text(client: &Client, cf: &CfStore, url: &str) -> Result<String> {
    let resp = cloudflare::send_with_retry(|| cf.apply(url, client.get(url)))?;
    check_status(resp)
}

/// Query the search endpoint and return its HTML fragment. Fails if the site
/// answers with an error or sends us elsewhere (domain moved).
fn post_search(client: &Client, cf: &CfStore, base_url: &str, query: &str) -> Result<String> {
    let url = reqwest::Url::parse(&format!("{base_url}{SEARCH_PATH}"))
        .with_context(|| format!("Adresse invalide : {base_url}"))?;
    let resp = cloudflare::send_with_retry(|| {
        cf.apply(
            url.as_str(),
            client.post(url.clone()).form(&[("query", query)]),
        )
    })
    .with_context(|| format!("Impossible de contacter {base_url}"))?;
    if *resp.url() != url {
        let redirected = resp.url().clone();
        check_status(resp)?;
        bail!("{base_url} redirige vers {redirected}");
    }
    check_status(resp)
}

/// Check that a mirror really serves the catalogue, not just any page.
pub fn check_mirror(client: &Client, base_url: &str) -> Result<()> {
    let cf = CfStore::read_default();
    post_search(client, &cf, base_url, "a").map(|_| ())
}

pub struct AnimeSama {
    /// Live base URL, resolved at startup (see `crate::config`).
    base_url: String,
    client: Client,
    cf: CfStore,
}

impl AnimeSama {
    pub fn new(base_url: String) -> Self {
        Self::with_cf(base_url, CfStore::read_default())
    }

    pub fn with_cf(base_url: String, cf: CfStore) -> Self {
        let client = cloudflare::build_client().unwrap_or_else(|_| Client::new());
        Self {
            base_url,
            client,
            cf,
        }
    }

    /// Parse panneauAnime() calls from the anime page JS to extract seasons.
    /// Format: panneauAnime("Saga 1 (East Blue)", "saison1/vostfr");
    fn parse_panneau_calls(html: &str) -> Vec<(String, String, String)> {
        // The page documents these calls in comments, and hides a season by
        // putting its call in one: drop those, but only inside scripts since
        // "/*" also appears in plain HTML (accept="image/*").
        let comments = Regex::new(r"(?s:/\*.*?\*/|<!--.*?-->)|(?m:^\s*//.*$)").unwrap();
        let scripts: String = Html::parse_document(html)
            .select(&Selector::parse("script").unwrap())
            .map(|script| script.text().collect::<String>() + "\n")
            .collect();
        let scripts = comments.replace_all(&scripts, "");

        let re = Regex::new(r#"panneauAnime\("([^"]+)",\s*"([^"]+)/([^"]+)"\)"#).unwrap();
        re.captures_iter(&scripts)
            .map(|cap| {
                (
                    cap[1].to_string(), // label
                    cap[2].to_string(), // path (e.g. "saison1")
                    cap[3].to_string(), // lang (e.g. "vostfr")
                )
            })
            .collect()
    }

    /// Parse the epsN arrays of the page of a season, or of episodes.js: one
    /// array per video host, one position per episode.
    ///
    /// Positions left empty by every host are skipped, without renumbering the
    /// next episodes. The players of known hosts come first.
    fn parse_episodes(text: &str, page: &str) -> Vec<Episode> {
        static ARRAYS: LazyLock<Regex> =
            LazyLock::new(|| Regex::new(r"var\s+eps(\d+)\s*=\s*\[([^\]]*)\]").unwrap());
        static FINAL_ORDER: LazyLock<Regex> =
            LazyLock::new(|| Regex::new(r"epsOrdreFinal\s*=\s*true").unwrap());

        // Each link: host, then a mark when the video is deleted.
        let links: HashMap<String, Vec<Value>> = object(text, "epsMeta");
        let hosts: HashMap<String, Value> = object(text, "lecteursInfos");
        let is_dead = |host: &str| {
            hosts.iter().any(|(dead, info)| {
                let sub = host.strip_suffix(dead.as_str());
                info["mort"] == true && sub.is_some_and(|s| s.is_empty() || s.ends_with('.'))
            })
        };
        let broken = list(text, "liensHS");

        let mut arrays: Vec<(u32, Vec<String>)> = ARRAYS
            .captures_iter(text)
            .filter_map(|array| Some((array[1].parse().ok()?, strings(&array[2]))))
            .collect();
        arrays.sort_by_key(|(host, _)| *host);
        // The site does the same.
        if arrays.len() > 1 && !FINAL_ORDER.is_match(text) {
            arrays.swap(0, 1);
        }

        let mut found: BTreeMap<u32, Video> = BTreeMap::new();
        for (number, entry) in arrays.iter().flat_map(|(_, array)| (1..).zip(array)) {
            let entry = entry.trim();
            let video = || Video {
                page: Some(page.into()),
                ..Video::default()
            };
            if broken.iter().any(|link| link == entry) {
                continue;
            }
            if let Some(id) = entry.strip_prefix("lien:") {
                let about = links.get(id).map(Vec::as_slice).unwrap_or_default();
                let host = about.first().and_then(Value::as_str).unwrap_or_default();
                let deleted = about.get(1).and_then(Value::as_i64).unwrap_or(0) != 0;
                if !deleted && !is_dead(host) {
                    let (id, host) = (id.into(), host.into());
                    let video = found.entry(number).or_insert_with(video);
                    video.links.push(Link { id, host });
                }
                continue;
            }
            let url = absolute(entry);
            if url.starts_with("http") && !broken.contains(&url) && !is_dead(&host_of(&url)) {
                let video = found.entry(number).or_insert_with(video);
                video.players.push(url);
            }
        }
        found
            .into_iter()
            .map(|(number, mut video)| {
                video.players.sort_by_key(|url| !hosts::is_known(url));
                video.links.sort_by_key(|link| !link.may_be_known());
                Episode {
                    number,
                    label: None,
                    video,
                }
            })
            .collect()
    }

    /// `None` when the page does not exist.
    fn find_page(&self, url: &str) -> Result<Option<String>> {
        let resp = cloudflare::send_with_retry(|| self.cf.apply(url, self.client.get(url)))?;
        match resp.status() {
            StatusCode::NOT_FOUND => Ok(None),
            _ => check_status(resp).map(Some),
        }
    }

    fn episodes_url(&self, anime: &AnimeResult, season_id: &str, lang: &str) -> String {
        format!(
            "{}/catalogue/{}/{season_id}/{lang}/episodes.js",
            self.base_url, anime.slug
        )
    }
}

impl Source for AnimeSama {
    fn search(&self, query: &str) -> Result<Vec<AnimeResult>> {
        let body = post_search(&self.client, &self.cf, &self.base_url, query)?;

        let document = Html::parse_fragment(&body);
        let link_selector = Selector::parse("a.asn-search-result").unwrap();
        let title_selector = Selector::parse("h3.asn-search-result-title").unwrap();
        let kinds_selector = Selector::parse(".asn-search-meta").unwrap();

        let mut results = Vec::new();

        for card in document.select(&link_selector) {
            let href = match card.value().attr("href") {
                Some(h) => h.to_string(),
                None => continue,
            };

            let name = card
                .select(&title_selector)
                .next()
                .map(|el| el.text().collect::<String>().trim().to_string())
                .unwrap_or_default();

            if name.is_empty() {
                continue;
            }

            let slug = href
                .trim_end_matches('/')
                .rsplit('/')
                .next()
                .unwrap_or("")
                .to_string();

            if slug.is_empty() {
                continue;
            }

            // "Anime · Scans · 2023"
            let kinds = card.select(&kinds_selector).next();
            let kinds = kinds.map(|kinds| kinds.text().collect::<String>());
            let only_scans = kinds.is_some_and(|kinds| {
                let is_year = |kind: &str| kind.bytes().all(|b| b.is_ascii_digit());
                let mut kinds = kinds.split('·').map(str::trim).filter(|k| !is_year(k));
                kinds.next() == Some("Scans") && kinds.next().is_none()
            });
            if only_scans {
                continue;
            }

            results.push(AnimeResult { name, slug });
        }

        Ok(results)
    }

    fn get_seasons(&self, anime: &AnimeResult) -> Result<Vec<SeasonInfo>> {
        let body = get_text(&self.client, &self.cf, &self.page(anime, None))
            .context("Impossible de charger la fiche")?;

        let mut seasons: Vec<SeasonInfo> = Vec::new();
        for (label, id, lang) in Self::parse_panneau_calls(&body) {
            match seasons.iter_mut().find(|s| s.id == id) {
                Some(season) if season.langs.contains(&lang) => {}
                Some(season) => season.langs.push(lang),
                None => seasons.push(SeasonInfo {
                    id,
                    label,
                    langs: vec![lang],
                }),
            }
        }
        Ok(seasons)
    }

    fn probe_langs(&self, anime: &AnimeResult, season: &SeasonInfo) -> Result<LangProbe> {
        let mut probe = LangProbe {
            langs: season.langs.clone(),
            unverified: false,
        };
        // The page of the season lists them all.
        if let Some(lang) = season.langs.first() {
            match self.find_page(&self.page(anime, Some((&season.id, lang)))) {
                Ok(page) => {
                    let langs = list(&page.unwrap_or_default(), "languesDispo");
                    if !langs.is_empty() {
                        probe.langs.extend(langs);
                        let mut seen = HashSet::new();
                        probe.langs.retain(|lang| seen.insert(lang.clone()));
                        return Ok(probe);
                    }
                }
                Err(_) => {
                    probe.unverified = true;
                    return Ok(probe);
                }
            }
        }
        // Older versions of the site have one file per language.
        for lang in ["vostfr", "vf", "va"] {
            if probe.langs.iter().any(|l| l == lang) {
                continue;
            }
            let url = self.episodes_url(anime, &season.id, lang);
            let status =
                cloudflare::send_with_retry(|| self.cf.apply(&url, self.client.head(&url)))?
                    .status();
            if status.is_success() {
                probe.langs.push(lang.into());
            } else if status != StatusCode::NOT_FOUND {
                probe.unverified = true;
            }
        }
        Ok(probe)
    }

    fn get_episodes(
        &self,
        anime: &AnimeResult,
        season_id: &str,
        lang: &str,
    ) -> Result<Vec<Episode>> {
        let page = self.page(anime, Some((season_id, lang)));
        let html = self.find_page(&page);
        let html = html.context("Impossible de charger les épisodes")?;
        let mut episodes = Self::parse_episodes(&html.unwrap_or_default(), &page);
        if episodes.is_empty() {
            // Older versions of the site keep the list in another file.
            let url = self.episodes_url(anime, season_id, lang);
            let js = get_text(&self.client, &self.cf, &url)
                .context("Impossible de charger les épisodes")?;
            episodes = Self::parse_episodes(&js, &page);
        }
        if episodes.is_empty() {
            bail!("Aucun épisode trouvé pour cette saison et cette langue");
        }
        Ok(episodes)
    }

    fn page(&self, anime: &AnimeResult, season: Option<(&str, &str)>) -> String {
        let anime = format!("{}/catalogue/{}/", self.base_url, anime.slug);
        match season {
            Some((season, lang)) => format!("{anime}{season}/{lang}/"),
            None => anime,
        }
    }
}

/// Ask the site for the address of these players, as its own page does when an
/// episode is watched. Only those the app can read are worth a request.
pub fn open_links(page: &str, links: &[Link], cancel: &CancelToken) -> Result<Vec<String>> {
    static TOKEN: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r#"epsJeton\s*=\s*["']([^"']*)["']"#).unwrap());

    let (client, cf) = (cloudflare::build_client()?, CfStore::read_default());
    // The token does not last: never keep it.
    let html =
        get_text(&client, &cf, page).context("Impossible de charger la page de l'épisode")?;
    let token = TOKEN.captures(&html).map(|found| found[1].to_string());
    let token = token.unwrap_or_default();

    let mut players = vec![];
    let mut failure = anyhow!("Aucun lecteur pris en charge pour cet épisode");
    for link in links.iter().filter(|link| link.may_be_known()) {
        let mut url = reqwest::Url::parse(page)?.join(LINK_PATH)?;
        url.query_pairs_mut()
            .append_pair("j", &token)
            .append_pair("l", &link.id);
        let ask = || {
            let request = client.get(url.clone()).header(REFERER, page);
            open_link(cloudflare::send_with_retry(|| {
                let request = request.try_clone().expect("no body");
                cf.apply(url.as_str(), request)
            })?)
        };
        for attempt in 0..2 {
            if cancel.is_cancelled() {
                bail!("Recherche interrompue");
            }
            if attempt > 0 {
                thread::sleep(PAUSE);
            }
            match ask() {
                Ok(Some(player)) => {
                    players.push(player);
                    break;
                }
                // Deleted since then.
                Ok(None) => {
                    failure = anyhow!("Le site n'a plus cette vidéo (lien absent)");
                    break;
                }
                Err(e) => failure = e,
            }
        }
    }
    match players.is_empty() {
        true => Err(failure),
        false => Ok(players),
    }
}

/// `None` when the site no longer has this link.
fn open_link(resp: Response) -> Result<Option<String>> {
    let status = resp.status();
    let blocked = |body: &str| cloudflare::is_blocked_body(status, body);
    let body = resp.text()?;
    let answer: Value = serde_json::from_str(&body).unwrap_or_default();
    match (answer["u"].as_str(), answer["erreur"].as_str()) {
        (Some(url), _) => Ok(Some(absolute(url))),
        (None, Some("absent")) => Ok(None),
        (None, Some(error)) => bail!("anime-sama a refusé le lien ({error})"),
        (None, None) if blocked(&body) => {
            bail!("accès refusé par le site ({})", status.as_u16())
        }
        (None, None) => bail!("anime-sama n'a pas donné le lien (réponse {status})"),
    }
}

fn absolute(url: &str) -> String {
    match url.strip_prefix("//") {
        Some(rest) => format!("https://{rest}"),
        None => url.into(),
    }
}

/// Strings of a JavaScript array, the empty ones included.
fn strings(array: &str) -> Vec<String> {
    static STRINGS: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r#"'([^']*)'|"([^"]*)""#).unwrap());
    STRINGS
        .captures_iter(array)
        .map(|s| s.get(1).or(s.get(2)).unwrap().as_str().to_string())
        .collect()
}

/// Array of strings given to a variable by a page.
fn list(page: &str, name: &str) -> Vec<String> {
    let array = Regex::new(&format!(r"\b{name}\s*=\s*\[([^\]]*)\]")).unwrap();
    array
        .captures(page)
        .map(|found| strings(&found[1]))
        .unwrap_or_default()
}

/// Object given to a variable by a page. Empty when it cannot be read.
fn object<T: DeserializeOwned>(page: &str, name: &str) -> HashMap<String, T> {
    let object = Regex::new(&format!(r"(?s)\b{name}\s*=\s*(\{{.*?\}})\s*;")).unwrap();
    object
        .captures(page)
        .and_then(|found| serde_json::from_str(&found[1]).ok())
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_server::{Response, serve};

    const HIT: &str = r#"<a href="/catalogue/test/" class="asn-search-result"><h3 class="asn-search-result-title">Test</h3></a>"#;

    fn anime() -> AnimeResult {
        AnimeResult {
            name: "Test".into(),
            slug: "test".into(),
        }
    }

    fn season(langs: &[&str]) -> SeasonInfo {
        SeasonInfo {
            id: "saison1".into(),
            label: "Saga 1".into(),
            langs: langs.iter().map(|l| l.to_string()).collect(),
        }
    }

    #[test]
    fn search_encodes_special_characters() {
        let base = serve(|req| match req.body.as_str() {
            "query=tom+%26+jerry+%2B" => Response::new(200, HIT),
            _ => Response::new(200, ""),
        });
        let results = AnimeSama::new(base).search("tom & jerry +").unwrap();
        assert_eq!(results.len(), 1);
    }

    #[test]
    fn search_reports_http_errors() {
        let base = serve(|_| Response::new(404, "Not Found"));
        let err = AnimeSama::new(base).search("x").unwrap_err();
        assert!(format!("{err:#}").contains("404"), "{err:#}");
    }

    #[test]
    fn search_reports_a_moved_site_instead_of_no_results() {
        let base = serve(|req| match req.path.as_str() {
            "/transfert/" => Response::new(200, "transfert"),
            _ => Response::redirect("/transfert/"),
        });
        let err = AnimeSama::new(base).search("x").unwrap_err();
        assert!(format!("{err:#}").contains("/transfert/"), "{err:#}");
    }

    #[test]
    fn blocked_episodes_are_reported_as_blocked() {
        let base = serve(|_| Response::new(403, "Attention Required! | Cloudflare"));
        let err = AnimeSama::with_cf(base, CfStore::default())
            .get_episodes(&anime(), "saison1", "vostfr")
            .unwrap_err();
        let message = format!("{err:#}");
        assert!(message.contains("403"), "{message}");
        assert!(message.contains("protection Cloudflare"), "{message}");
        assert!(message.contains("cf_clearance"), "{message}");
    }

    #[test]
    fn botblocker_200_page_is_reported_as_blocked() {
        let base = serve(|_| Response::new(200, "<html>globus.studio botblocker</html>"));
        let err = AnimeSama::with_cf(base, CfStore::default())
            .get_episodes(&anime(), "saison1", "vostfr")
            .unwrap_err();
        let message = format!("{err:#}");
        assert!(message.contains("BotBlocker"), "{message}");
        assert!(message.contains("cf_clearance"), "{message}");
    }

    #[test]
    fn configured_cf_clearance_is_sent_on_source_requests() {
        let base = serve(|req| {
            assert_eq!(req.header("cookie"), Some("cf_clearance=tok123"));
            assert_eq!(req.header("user-agent"), Some("Browser/1.0"));
            match (req.method.as_str(), req.path.as_str()) {
                ("POST", "/template-php/defaut/fetch.php") => Response::new(200, HIT),
                ("GET", "/catalogue/test/") => Response::new(
                    200,
                    r#"<script>panneauAnime("Saga 1", "saison1/vostfr");</script>"#,
                ),
                ("HEAD", "/catalogue/test/saison1/vf/episodes.js") => Response::new(200, ""),
                ("GET", "/catalogue/test/saison1/vostfr/episodes.js") => {
                    Response::new(200, "var eps1 = ['https://video.sibnet.ru/1'];")
                }
                _ => Response::new(404, ""),
            }
        });
        let saved = r#"{"127.0.0.1": {"token": "cf_clearance=tok123", "ua": "Browser/1.0"}}"#;
        let cf = serde_json::from_str(saved).unwrap();
        let source = AnimeSama::with_cf(base, cf);
        assert_eq!(source.search("test").unwrap().len(), 1);
        let seasons = source.get_seasons(&anime()).unwrap();
        assert_eq!(seasons.len(), 1);
        let probe = source.probe_langs(&anime(), &seasons[0]).unwrap();
        assert!(probe.langs.contains(&"vf".to_string()));
        assert_eq!(
            source
                .get_episodes(&anime(), "saison1", "vostfr")
                .unwrap()
                .len(),
            1
        );
    }

    #[test]
    fn a_missing_episode_does_not_shift_the_next_ones() {
        let base = serve(|req| match req.path.as_str() {
            "/catalogue/test/saison1/vf/episodes.js" => Response::new(
                200,
                "var eps1 = ['https://video.sibnet.ru/1', '', 'https://exemple.org/3'];\n\
                 var eps2 = [\n'https://exemple.org/1',\n'',\n'https://sendvid.com/3',\n];",
            ),
            _ => Response::new(404, ""),
        });
        let episodes = AnimeSama::new(base.clone())
            .get_episodes(&anime(), "saison1", "vf")
            .unwrap();
        let expected = [
            (
                1,
                vec!["https://video.sibnet.ru/1", "https://exemple.org/1"],
            ),
            (3, vec!["https://sendvid.com/3", "https://exemple.org/3"]),
        ];
        let found: Vec<_> = episodes
            .iter()
            .map(|e| {
                (
                    e.number,
                    e.video.players.iter().map(String::as_str).collect(),
                )
            })
            .collect();
        assert_eq!(found, expected);
        // Some hosts want to know which page shows their player.
        let page = format!("{base}/catalogue/test/saison1/vf/");
        assert_eq!(episodes[0].video.page, Some(page));
    }

    #[test]
    fn unlisted_languages_are_probed() {
        let base = serve(|req| match (req.method.as_str(), req.path.as_str()) {
            ("HEAD", "/catalogue/test/saison1/vf/episodes.js") => Response::new(200, ""),
            _ => Response::new(404, ""),
        });
        let probe = AnimeSama::new(base)
            .probe_langs(&anime(), &season(&["vostfr"]))
            .unwrap();
        assert_eq!(
            probe,
            LangProbe {
                langs: vec!["vostfr".into(), "vf".into()],
                unverified: false
            }
        );
    }

    #[test]
    fn a_refused_probe_is_not_an_absent_language() {
        let base = serve(|_| Response::new(403, ""));
        let probe = AnimeSama::new(base)
            .probe_langs(&anime(), &season(&["vostfr"]))
            .unwrap();
        assert_eq!(
            probe,
            LangProbe {
                langs: vec!["vostfr".into()],
                unverified: true
            }
        );
    }

    #[test]
    fn commented_out_seasons_are_ignored() {
        let html = r#"<input accept="image/*"><script>
            /* exemple :
               panneauAnime("nom", "saison1/vostfr"); */
            // panneauAnime("nom", "saison2/vostfr");
            panneauAnime("Films", "film/vostfr"); // https://example.com
        </script>"#;
        let calls = AnimeSama::parse_panneau_calls(html);
        assert_eq!(calls, [("Films".into(), "film".into(), "vostfr".into())]);
    }

    #[test]
    fn seasons_keep_their_label_and_cost_a_single_request() {
        let base = serve(|req| match (req.method.as_str(), req.path.as_str()) {
            ("GET", "/catalogue/test/") => Response::new(
                200,
                r#"<script>panneauAnime("Saga 1", "saison1/vostfr"); panneauAnime("B", "saison1/vostfr");
                   panneauAnime("Films", "film/vf");</script>"#,
            ),
            // Any other request would panic the server and fail the test.
            _ => panic!("unexpected request"),
        });
        let seasons = AnimeSama::new(base).get_seasons(&anime()).unwrap();
        let films = SeasonInfo {
            id: "film".into(),
            label: "Films".into(),
            langs: vec!["vf".into()],
        };
        assert_eq!(seasons, [season(&["vostfr"]), films]);
    }

    /// Page of a season as the site writes it since the end of 2026.
    const SEASON_PAGE: &str = r#"<script data-source="bdd">var eps1 = ["lien:11","","lien:13", "lien:14"];
        var eps2 = ["lien:21","","//sendvid.com/x","https://uqload.vc/4"];
        var epsMeta = {"11":["exemple.org"],"21":["ansembed.net"],"13":["uqload.vc", 1],"14":["www.sibnet.ru"]};
        var epsJeton = "12.34.ab+c";
        var epsOrdreFinal = true;</script>
        <script>var languesDispo = ["vostfr","vf"];
        var lecteursInfos = {"sibnet.ru":{"nom":"Sibnet","mort":true},"uqload.vc":{"nom":"Uqload"}};
        var liensHS = ["https://uqload.vc/9"];</script>"#;

    fn new_site() -> String {
        serve(|req| match (req.method.as_str(), req.path.as_str()) {
            ("GET", "/catalogue/test/saison1/vostfr/") => Response::new(200, SEASON_PAGE),
            // What the site does now. Nobody should ask.
            _ => Response::new(403, "Attention Required! | Cloudflare"),
        })
    }

    fn link(id: &str, host: &str) -> Link {
        Link {
            id: id.into(),
            host: host.into(),
        }
    }

    #[test]
    fn the_page_of_a_season_gives_its_episodes() {
        let base = new_site();
        let episodes = AnimeSama::with_cf(base.clone(), CfStore::default())
            .get_episodes(&anime(), "saison1", "vostfr")
            .unwrap();
        let numbers: Vec<_> = episodes.iter().map(|e| e.number).collect();
        assert_eq!(numbers, [1, 3, 4]);
        let video = |i: usize| &episodes[i].video;
        // A known host first, whatever the order of the site.
        let links = [link("21", "ansembed.net"), link("11", "exemple.org")];
        assert_eq!(video(0).links, links);
        // Deleted videos and dead hosts are left out.
        assert_eq!(video(1).links, []);
        assert_eq!(video(1).players, ["https://sendvid.com/x"]);
        assert_eq!(video(2).links, []);
        assert_eq!(video(2).players, ["https://uqload.vc/4"]);
        let page = format!("{base}/catalogue/test/saison1/vostfr/");
        assert_eq!(video(0).page, Some(page));
    }

    #[test]
    fn the_players_reported_broken_are_left_out() {
        let page = r#"var eps1 = ["https://uqload.vc/9", "https://uqload.vc/8"];
            var eps2 = ["lien:1"]; var liensHS = ["https://uqload.vc/9", "lien:1"];"#;
        let episodes = AnimeSama::parse_episodes(page, "p");
        assert_eq!(episodes.len(), 1);
        assert_eq!(episodes[0].number, 2);
    }

    #[test]
    fn without_a_final_order_the_second_player_comes_first() {
        let page = r#"var eps1 = ["https://uqload.vc/1"]; var eps2 = ["https://uqload.vc/2"];"#;
        let players = |page: &str| {
            AnimeSama::parse_episodes(page, "p")[0]
                .video
                .players
                .clone()
        };
        assert_eq!(players(page)[0], "https://uqload.vc/2");
        let page = format!("{page} var epsOrdreFinal = true;");
        assert_eq!(players(&page)[0], "https://uqload.vc/1");
    }

    #[test]
    fn the_page_of_a_season_gives_its_languages() {
        let probe = AnimeSama::with_cf(new_site(), CfStore::default())
            .probe_langs(&anime(), &season(&["vostfr"]))
            .unwrap();
        let langs = vec!["vostfr".into(), "vf".into()];
        assert_eq!(
            probe,
            LangProbe {
                langs,
                unverified: false
            }
        );
    }

    #[test]
    fn links_are_opened_with_the_token_of_the_page() {
        let base = serve(|req| {
            let referer = req.header("referer").unwrap_or_default().to_string();
            match req.path.as_str() {
                "/s/" => Response::new(200, SEASON_PAGE),
                "/api/lien.php?j=12.34.ab%2Bc&l=21" if referer.ends_with("/s/") => {
                    Response::new(200, r#"{"u":"//ansembed.net/e"}"#)
                }
                _ => Response::new(404, r#"{"erreur":"absent"}"#),
            }
        });
        let page = format!("{base}/s/");
        let open = |links: &[Link]| open_links(&page, links, &CancelToken::default());
        let found = open(&[link("99", "uqload.vc"), link("21", "ansembed.net")]);
        assert_eq!(found.unwrap(), ["https://ansembed.net/e"]);
        let error = open(&[link("99", "uqload.vc")]).unwrap_err().to_string();
        assert!(error.contains("absent"), "{error}");
    }

    #[test]
    fn scans_are_not_animes() {
        let card = |slug, meta| {
            format!(
                r#"<a href="/catalogue/{slug}" class="asn-search-result"><h3 class="asn-search-result-title">{slug}</h3><p class="asn-search-meta">{meta}</p></a>"#
            )
        };
        let cards = [
            card("a", "Anime · Scans · 2023"),
            card("b", "Scans · 2023"),
            card("c", "Film"),
        ];
        let base = serve(move |_| Response::new(200, cards.concat()));
        let found = AnimeSama::with_cf(base, CfStore::default())
            .search("x")
            .unwrap();
        let slugs: Vec<_> = found.iter().map(|a| a.slug.as_str()).collect();
        assert_eq!(slugs, ["a", "c"]);
    }

    #[test]
    fn a_season_hidden_like_html_is_ignored() {
        let html = r#"<script><!--panneauAnime("Cachée", "saison2/vostfr");-->
            panneauAnime("Saison 1", "saison1/vostfr");</script>"#;
        assert_eq!(AnimeSama::parse_panneau_calls(html).len(), 1);
    }
}
