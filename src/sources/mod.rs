//! The sites the animes come from.

pub mod anime_sama;
pub mod catalog;
pub mod voir_anime;

use crate::hosts;
use anyhow::{Context, Result, bail};
use reqwest::Url;
use reqwest::blocking::Client;
use serde::{Deserialize, Serialize};

pub const USER_AGENT: &str = "ani-dl";

/// In the order of the results.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Site {
    VoirAnime,
    AnimeSama,
}

impl Site {
    pub const ALL: [Self; 2] = [Self::VoirAnime, Self::AnimeSama];

    pub fn name(self) -> &'static str {
        match self {
            Self::VoirAnime => "voiranime",
            Self::AnimeSama => "anime-sama",
        }
    }

    /// The slugs of anime-sama came first: they have no mark.
    pub fn of(slug: &str) -> Self {
        match slug.starts_with(voir_anime::MARK) {
            true => Self::VoirAnime,
            false => Self::AnimeSama,
        }
    }
}

/// A search result from a source catalog.
#[derive(Debug, Clone, PartialEq)]
pub struct AnimeResult {
    pub name: String,
    /// Identifier, unique among all the sites.
    pub slug: String,
}

impl AnimeResult {
    pub fn site(&self) -> Site {
        Site::of(&self.slug)
    }
}

/// A season, or any other group of episodes (films, OAV...).
#[derive(Debug, Clone, PartialEq)]
pub struct SeasonInfo {
    /// Identifier on the source, e.g. `saison1`.
    pub id: String,
    pub label: String,
    /// Languages announced by the anime page.
    pub langs: Vec<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Episode {
    pub number: u32,
    /// Name on the site, when it is not its number: "12.5", "OAV"...
    pub label: Option<String>,
    pub video: Video,
}

/// Where to find the video of an episode.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(from = "SavedVideo")]
pub struct Video {
    /// Pages of the video on its hosts, the preferred one first.
    pub players: Vec<String>,
    /// Players whose address is asked to the site when they are needed.
    pub links: Vec<Link>,
    /// Page of the site. It lists the players when none is known yet.
    pub page: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Link {
    pub id: String,
    /// Empty when the site does not tell.
    pub host: String,
}

impl Link {
    pub fn may_be_known(&self) -> bool {
        self.host.is_empty() || hosts::is_known_host(&self.host)
    }
}

#[derive(Deserialize)]
#[serde(untagged)]
enum SavedVideo {
    /// Only one player was kept before.
    Player(String),
    Video {
        players: Vec<String>,
        #[serde(default)]
        links: Vec<Link>,
        page: Option<String>,
    },
}

impl From<SavedVideo> for Video {
    fn from(saved: SavedVideo) -> Self {
        match saved {
            SavedVideo::Player(url) => Self {
                players: vec![url],
                ..Self::default()
            },
            SavedVideo::Video {
                players,
                links,
                page,
            } => Self {
                players,
                links,
                page,
            },
        }
    }
}

impl Video {
    /// `false` when no player is on a host the app can read.
    pub fn is_playable(&self) -> bool {
        if self.players.is_empty() && self.links.is_empty() {
            return self.page.is_some();
        }
        self.players.iter().any(|url| hosts::is_known(url))
            || self.links.iter().any(Link::may_be_known)
    }

    /// Host of the preferred player.
    pub fn host(&self) -> String {
        match (self.players.first(), self.links.first()) {
            (None, Some(link)) => link.host.clone(),
            _ => host_of(self.address()),
        }
    }

    /// Address to open in a browser.
    pub fn address(&self) -> &str {
        let url = self.players.first().or(self.page.as_ref());
        url.map_or("", String::as_str)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct LangProbe {
    pub langs: Vec<String>,
    /// Some languages could not be checked (the source refused to answer).
    pub unverified: bool,
}

/// Trait that any anime source must implement.
pub trait Source: Send + Sync {
    /// Search for animes by name.
    fn search(&self, query: &str) -> Result<Vec<AnimeResult>>;

    /// Seasons of an anime, in the order of the source.
    fn get_seasons(&self, anime: &AnimeResult) -> Result<Vec<SeasonInfo>>;

    /// Announced languages, plus those the page does not mention.
    fn probe_langs(&self, anime: &AnimeResult, season: &SeasonInfo) -> Result<LangProbe>;

    /// Episodes of a season in one language.
    fn get_episodes(
        &self,
        anime: &AnimeResult,
        season_id: &str,
        lang: &str,
    ) -> Result<Vec<Episode>>;

    /// Address to open in a browser, for an anime or a (season, language).
    fn page(&self, anime: &AnimeResult, season: Option<(&str, &str)>) -> String;
}

/// Domain of an address, without `www`.
pub fn host_of(url: &str) -> String {
    let url = Url::parse(url).ok();
    let host = url.as_ref().and_then(Url::host_str).unwrap_or_default();
    host.trim_start_matches("www.").to_string()
}

/// Text of a page. An error status is an error, not a page.
pub fn get_page(client: &Client, url: &str) -> Result<String> {
    let host = host_of(url);
    let resp = client
        .get(url)
        .send()
        .with_context(|| format!("Impossible de contacter {host}"))?;
    if !resp.status().is_success() {
        bail!("{host} a répondu {}", resp.status());
    }
    Ok(resp.text()?)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn video(players: &[&str], page: Option<&str>) -> Video {
        Video {
            players: players.iter().map(|url| url.to_string()).collect(),
            links: vec![],
            page: page.map(str::to_string),
        }
    }

    #[test]
    fn a_link_is_playable_when_its_host_is_known() {
        let linked = |host: &str| Video {
            links: vec![Link {
                id: "1".into(),
                host: host.into(),
            }],
            ..video(&[], Some("https://site/1"))
        };
        assert!(linked("uqload.vc").is_playable());
        assert!(linked("").is_playable(), "only the site can tell");
        assert!(!linked("exemple.org").is_playable());
        assert_eq!(linked("exemple.org").host(), "exemple.org");
        // The address of the video is not known: show the page.
        assert_eq!(linked("uqload.vc").address(), "https://site/1");
    }

    #[test]
    fn a_video_needs_a_known_host_or_a_page_to_read() {
        let (known, unknown) = ("https://sendvid.com/x", "https://exemple.org/x");
        assert!(video(&[unknown, known], None).is_playable());
        assert!(!video(&[unknown], Some("https://site/1")).is_playable());
        assert!(video(&[], Some("https://site/1")).is_playable());
        assert_eq!(video(&[known], Some("p")).address(), known);
        assert_eq!(video(&[], Some("p")).address(), "p");
    }

    #[test]
    fn a_video_saved_as_a_single_address_is_still_read() {
        let old: Video = serde_json::from_str(r#""https://sendvid.com/x""#).unwrap();
        assert_eq!(old, video(&["https://sendvid.com/x"], None));
        let new = video(&["a", "b"], Some("p"));
        let text = serde_json::to_string(&new).unwrap();
        assert_eq!(serde_json::from_str::<Video>(&text).unwrap(), new);
    }

    #[test]
    fn the_slug_tells_the_site() {
        assert_eq!(Site::of("naruto"), Site::AnimeSama);
        assert_eq!(Site::of("voiranime:anime/naruto"), Site::VoirAnime);
    }
}
