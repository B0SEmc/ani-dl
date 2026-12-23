pub mod anime_sama;

use anyhow::Result;

/// A search result from a source catalog.
#[derive(Debug, Clone, PartialEq)]
pub struct AnimeResult {
    pub name: String,
    pub slug: String,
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
    /// Page of the video, on its host.
    pub url: String,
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

/// Hosts that yt-dlp and mpv can read, in priority order.
pub const SUPPORTED_HOSTS: &[&str] = &["sibnet.ru", "sendvid.com"];

/// Position in `SUPPORTED_HOSTS`, `None` for other hosts.
pub fn host_rank(url: &str) -> Option<usize> {
    let url = reqwest::Url::parse(url).ok()?;
    let host = url.host_str()?;
    SUPPORTED_HOSTS.iter().position(|h| {
        host.strip_suffix(h)
            .is_some_and(|sub| sub.is_empty() || sub.ends_with('.'))
    })
}

pub fn is_playable(url: &str) -> bool {
    host_rank(url).is_some()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn playable_hosts_are_matched_on_the_domain() {
        assert!(is_playable("https://video.sibnet.ru/shell.php?videoid=1"));
        assert!(is_playable("https://sendvid.com/embed/x"));
        assert!(!is_playable("https://vidmoly.to/embed/x"));
        assert!(!is_playable("https://evil.example/?u=sibnet.ru"));
        assert!(!is_playable("https://notsibnet.ru/x"));
        assert!(!is_playable("n'importe quoi"));
    }
}
