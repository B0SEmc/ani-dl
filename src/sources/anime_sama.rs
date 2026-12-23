use crate::cloudflare::{self, CF_HELP, CfStore};
use anyhow::{Context, Result, bail};
use regex::Regex;
use reqwest::StatusCode;
use reqwest::blocking::{Client, Response};
use scraper::{Html, Selector};
use std::collections::BTreeMap;

use super::{AnimeResult, Episode, LangProbe, SeasonInfo, Source, host_rank};

const SEARCH_PATH: &str = "/template-php/defaut/fetch.php";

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
        // The page documents these calls in comments: drop those, but only
        // inside scripts since "/*" also appears in plain HTML (accept="image/*").
        let comments = Regex::new(r"(?s:/\*.*?\*/)|(?m:^\s*//.*$)").unwrap();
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

    /// Parse the epsN arrays of episodes.js: one array per video host, one
    /// position per episode.
    ///
    /// Each episode gets the URL of its best host. Positions left empty by
    /// every host are skipped, without renumbering the next episodes.
    fn parse_episodes_js(js: &str) -> Vec<Episode> {
        let arrays = Regex::new(r"var\s+eps\d+\s*=\s*\[([^\]]*)\]").unwrap();
        let strings = Regex::new(r#"'([^']*)'|"([^"]*)""#).unwrap();

        let mut best: BTreeMap<u32, &str> = BTreeMap::new();
        for array in arrays.captures_iter(js) {
            let content = array.get(1).unwrap().as_str();
            for (number, string) in (1..).zip(strings.captures_iter(content)) {
                let url = string.get(1).or(string.get(2)).unwrap().as_str().trim();
                if !url.starts_with("http") {
                    continue;
                }
                let rank = |url| host_rank(url).unwrap_or(usize::MAX);
                let current = best.entry(number).or_insert(url);
                if rank(url) < rank(current) {
                    *current = url;
                }
            }
        }
        best.into_iter()
            .map(|(number, url)| Episode {
                number,
                url: url.into(),
            })
            .collect()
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
        let url = self.episodes_url(anime, season_id, lang);
        let js =
            get_text(&self.client, &self.cf, &url).context("Impossible de charger les épisodes")?;
        let episodes = Self::parse_episodes_js(&js);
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
        let mut cf = CfStore::default();
        cf.set(&base, "cf_clearance=tok123", Some("Browser/1.0".into()));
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
                "var eps1 = ['https://video.sibnet.ru/1', '', 'https://vidmoly.to/3'];\n\
                 var eps2 = [\n'https://vidmoly.to/1',\n'',\n'https://sendvid.com/3',\n];",
            ),
            _ => Response::new(404, ""),
        });
        let episodes = AnimeSama::new(base)
            .get_episodes(&anime(), "saison1", "vf")
            .unwrap();
        let expected = [
            (1, "https://video.sibnet.ru/1"),
            (3, "https://sendvid.com/3"),
        ];
        let found: Vec<_> = episodes
            .iter()
            .map(|e| (e.number, e.url.as_str()))
            .collect();
        assert_eq!(found, expected);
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
}
