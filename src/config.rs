//! Resilient base-URL resolution for anime-sama.
//!
//! anime-sama rotates its domain regularly (`.to`, `.xyz`, `.org`, `.fr`, ...),
//! so hardcoding a single host breaks the tool every time the domain moves.
//! Instead we resolve a live base URL at startup from, in order of precedence:
//!
//!   1. `ANIME_SAMA_BASE_URL` — explicit override, used as-is (no probing).
//!   2. `ANIME_SAMA_MIRRORS` (comma/newline separated) or the user config file
//!      `~/.config/ani-dl/mirrors.txt` — probed, first working one wins.
//!   3. The built-in default mirror list, also tried when every mirror of the
//!      config file fails (that file may be stale).
//!
//! The config file is auto-created (self-documented) on first run, so users can
//! react to a domain change by editing a text file instead of recompiling.

use crate::sources::anime_sama::check_mirror;
use anyhow::{Result, anyhow};
use std::env;
use std::fs;
use std::path::PathBuf;
use std::time::Duration;

/// Built-in fallback mirrors, tried in order when no config is provided.
const DEFAULT_MIRRORS: &[&str] = &[
    "https://anime-sama.tv",
    "https://anime-sama.xyz",
    "https://anime-sama.org",
    "https://anime-sama.fr",
];

const ENV_BASE_URL: &str = "ANIME_SAMA_BASE_URL";
const ENV_MIRRORS: &str = "ANIME_SAMA_MIRRORS";

/// Per-mirror health-check timeout.
const PROBE_TIMEOUT: Duration = Duration::from_secs(5);

/// The mirror to use, plus an optional message to show the user.
pub struct Resolved {
    pub url: String,
    /// Mirrors that did not answer correctly.
    pub skipped: usize,
    pub notice: Option<String>,
}

/// Resolve a live anime-sama base URL (without trailing slash).
pub fn resolve_base_url() -> Result<Resolved> {
    // 1. Explicit override wins — trust the user, skip the network probe.
    if let Ok(url) = env::var(ENV_BASE_URL) {
        let url = url.trim();
        if !url.is_empty() {
            return Ok(Resolved {
                url: normalize(url),
                skipped: 0,
                notice: None,
            });
        }
    }

    // 2/3. Build the ordered candidate list and probe it.
    pick_mirror(&candidate_mirrors())
}

/// Return the first mirror that serves the catalogue, noting those skipped.
fn pick_mirror(candidates: &[String]) -> Result<Resolved> {
    let client = reqwest::blocking::Client::builder()
        .timeout(PROBE_TIMEOUT)
        .user_agent("ani-dl")
        .build()?;

    let mut failures = Vec::new();
    for mirror in candidates {
        match check_mirror(&client, mirror) {
            Ok(()) => {
                let notice = (!failures.is_empty()).then(|| {
                    format!(
                        "Miroirs ignorés :\n{}\n→ {} est utilisé. Pour ne plus voir ce message, \
                         mets-le en premier dans {}",
                        failures.join("\n"),
                        mirror,
                        config_path().display()
                    )
                });
                return Ok(Resolved {
                    url: mirror.clone(),
                    skipped: failures.len(),
                    notice,
                });
            }
            Err(e) => failures.push(format!("  - {mirror} : {e}")),
        }
    }

    Err(anyhow!(
        "Aucun miroir anime-sama utilisable :\n{}\n\
         → Édite {} pour ajouter/réordonner un domaine à jour,\n\
         → ou force-le : ANIME_SAMA_BASE_URL=https://nouveau-domaine ani-dl",
        failures.join("\n"),
        config_path().display()
    ))
}

/// Build the ordered candidate list from env, config file, or defaults.
fn candidate_mirrors() -> Vec<String> {
    // Env list takes priority over the file.
    if let Ok(raw) = env::var(ENV_MIRRORS) {
        let list = parse_mirror_list(&raw);
        if !list.is_empty() {
            return list;
        }
    }

    // Then the user config file (auto-created on first run).
    if let Some(list) = read_config_mirrors()
        && !list.is_empty()
    {
        return with_defaults(list);
    }

    // Finally the built-in defaults.
    DEFAULT_MIRRORS.iter().map(|m| m.to_string()).collect()
}

/// Parse mirrors separated by newlines or commas, ignoring blanks and
/// `#` comments.
fn parse_mirror_list(raw: &str) -> Vec<String> {
    raw.lines()
        .filter(|line| !line.trim_start().starts_with('#'))
        .flat_map(|line| line.split(','))
        .map(str::trim)
        .filter(|mirror| !mirror.is_empty())
        .map(normalize)
        .collect()
}

/// Read mirrors from the config file, creating a documented default on first
/// run. Returns `None` if the file can't be read or created.
fn read_config_mirrors() -> Option<Vec<String>> {
    let path = config_path();
    if !path.exists() {
        // Best-effort: write a self-documenting default file for discovery.
        if let Some(parent) = path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        let _ = fs::write(&path, default_config_contents());
    }
    let contents = fs::read_to_string(&path).ok()?;
    Some(parse_mirror_list(&contents))
}

/// Path to the user mirror config.
pub fn config_path() -> PathBuf {
    crate::settings::config_dir().join("mirrors.txt")
}

/// Self-documenting default contents for `mirrors.txt`.
fn default_config_contents() -> String {
    let mut s = String::from(
        "# ani-dl — miroirs anime-sama\n\
         #\n\
         # Un domaine par ligne, testé de haut en bas : le premier qui répond est utilisé.\n\
         # anime-sama change régulièrement de domaine — ajoute ou réordonne les lignes ici\n\
         # sans avoir à recompiler. Lignes vides et lignes commençant par # ignorées.\n\
         #\n\
         # Override ponctuel : ANIME_SAMA_BASE_URL=https://mon-domaine ani-dl\n\
         \n",
    );
    for m in DEFAULT_MIRRORS {
        s.push_str(m);
        s.push('\n');
    }
    s
}

/// Normalize a mirror: ensure an `https://` scheme, drop any trailing slash.
fn normalize(url: &str) -> String {
    let url = url.trim().trim_end_matches('/');
    if url.starts_with("http://") || url.starts_with("https://") {
        url.to_string()
    } else {
        format!("https://{}", url)
    }
}

/// Append the built-in mirrors missing from the user's list.
fn with_defaults(mut list: Vec<String>) -> Vec<String> {
    for mirror in DEFAULT_MIRRORS {
        if !list.iter().any(|m| m == mirror) {
            list.push(mirror.to_string());
        }
    }
    list
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_server::{Response, serve};

    #[test]
    fn a_comma_in_a_comment_is_not_a_mirror() {
        assert_eq!(
            parse_mirror_list(&default_config_contents()),
            DEFAULT_MIRRORS
        );
        assert_eq!(
            parse_mirror_list("# a, b\nx.tv, y.tv"),
            ["https://x.tv", "https://y.tv"]
        );
    }

    #[test]
    fn accepts_a_mirror_whose_search_answers() {
        let base = serve(|req| match (req.method.as_str(), req.path.as_str()) {
            (_, "/") | ("POST", "/template-php/defaut/fetch.php") => Response::new(200, ""),
            _ => Response::new(404, ""),
        });
        assert_eq!(pick_mirror(std::slice::from_ref(&base)).unwrap().url, base);
    }

    #[test]
    fn rejects_a_mirror_that_only_announces_a_move() {
        let base = serve(|req| match req.path.as_str() {
            "/transfert/" => Response::new(200, "transfert vers un autre domaine"),
            _ => Response::redirect("/transfert/"),
        });
        assert!(pick_mirror(&[base]).is_err());
    }

    #[test]
    fn stale_user_list_still_falls_back_to_builtin_mirrors() {
        let list = with_defaults(vec![
            "https://old.example".into(),
            DEFAULT_MIRRORS[1].into(),
        ]);
        assert_eq!(list[0], "https://old.example");
        assert_eq!(list[1], DEFAULT_MIRRORS[1]);
        assert!(list.contains(&DEFAULT_MIRRORS[0].to_string()));
        assert_eq!(list.len(), DEFAULT_MIRRORS.len() + 1);
    }
}
