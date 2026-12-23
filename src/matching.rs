//! Which anime of the source is which title on TMDB.

use crate::library::LOCAL;
use crate::naming::normalize_title;
use crate::sources::{AnimeResult, Source};
use crate::tmdb::{Id, Title};
use anyhow::Result;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashSet};

/// Searches sent to the source for one title.
const QUERIES: usize = 5;
const NEAR: usize = 20;

/// One result, known by the source, by TMDB, or by both.
#[derive(Debug, Clone, PartialEq)]
pub struct Line {
    pub source: Option<AnimeResult>,
    pub title: Option<Title>,
}

/// What the user chose for an anime.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Choice {
    /// Name of the anime on the source, or of its folder.
    pub name: String,
    /// `None`: on purpose, no title.
    pub title: Option<Id>,
    /// Milliseconds since the Unix epoch.
    updated: i64,
}

/// Choices by slug, or by `local:` id for a folder without a source.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Choices(BTreeMap<String, Choice>);

#[derive(Debug, Clone, Default, PartialEq)]
pub struct SourceMatch {
    /// The only anime with one of the names.
    pub exact: Option<AnimeResult>,
    pub near: Vec<AnimeResult>,
}

impl SourceMatch {
    /// Same name, but maybe another anime: let the user choose.
    pub fn doubt(&mut self) {
        self.near.splice(0..0, self.exact.take());
    }
}

impl Choices {
    pub fn get(&self, key: &str) -> Option<&Choice> {
        self.0.get(key)
    }

    pub fn set(&mut self, key: &str, name: &str, title: Option<Id>, now: i64) {
        let choice = Choice {
            name: name.into(),
            title,
            updated: now,
        };
        self.0.insert(key.into(), choice);
    }

    /// This title is this anime of the source, and no other one.
    pub fn assign(&mut self, anime: &AnimeResult, title: Id, now: i64) {
        for (key, choice) in &mut self.0 {
            if choice.title == Some(title) && !key.starts_with(LOCAL) {
                choice.title = None;
                choice.updated = now;
            }
        }
        self.set(&anime.slug, &anime.name, Some(title), now);
    }

    pub fn source_of(&self, title: Id) -> Option<AnimeResult> {
        let matches = self
            .0
            .iter()
            .filter(|(key, choice)| choice.title == Some(title) && !key.starts_with(LOCAL));
        let (slug, choice) = matches.max_by_key(|(_, choice)| choice.updated)?;
        Some(AnimeResult {
            name: choice.name.clone(),
            slug: slug.clone(),
        })
    }

    /// Add what another window has saved: the latest choice wins.
    pub fn merge(&mut self, saved: Choices) {
        for (key, choice) in saved.0 {
            match self.0.get(&key) {
                Some(mine) if mine.updated >= choice.updated => {}
                _ => {
                    self.0.insert(key, choice);
                }
            }
        }
    }
}

/// Results of the source first, with their title when there is no doubt, then
/// the titles found on TMDB only.
pub fn merge(source: &[AnimeResult], titles: &[Title], choices: &Choices) -> Vec<Line> {
    let names: Vec<String> = source.iter().map(|a| normalize_title(&a.name)).collect();
    let mut used = HashSet::new();
    let mut lines = Vec::new();
    for (anime, name) in source.iter().zip(&names) {
        let title = match choices.get(&anime.slug) {
            Some(choice) => titles.iter().find(|t| Some(t.id) == choice.title),
            None => {
                let mut same = titles.iter().filter(|t| t.is_named(name));
                let alone = names.iter().filter(|n| *n == name).count() == 1;
                same.next().filter(|_| alone && same.next().is_none())
            }
        };
        let title = title.filter(|t| used.insert(t.id));
        lines.push(Line {
            source: Some(anime.clone()),
            title: title.cloned(),
        });
    }
    let others = titles.iter().filter(|t| !used.contains(&t.id));
    lines.extend(others.map(|title| Line {
        source: None,
        title: Some(title.clone()),
    }));
    lines
}

/// Look for a title on the source, under each of its names.
pub fn find_on_source(source: &dyn Source, names: &[String]) -> Result<SourceMatch> {
    let wanted: HashSet<String> = names
        .iter()
        .map(|name| normalize_title(name))
        .filter(|name| !name.is_empty())
        .collect();
    let mut asked = HashSet::new();
    // The source writes names in our alphabet.
    let queries = names
        .iter()
        .filter(|name| name.chars().any(|c| c.is_ascii_alphabetic()))
        .filter(|name| asked.insert(normalize_title(name)))
        .take(QUERIES);

    let mut near: Vec<AnimeResult> = Vec::new();
    for query in queries {
        let results = match source.search(query) {
            Ok(results) => results,
            Err(_) if !near.is_empty() => break,
            Err(e) => return Err(e),
        };
        let mut same = results
            .iter()
            .filter(|anime| wanted.contains(&normalize_title(&anime.name)));
        if let Some(anime) = same.next()
            && same.next().is_none()
        {
            return Ok(SourceMatch {
                exact: Some(anime.clone()),
                near: Vec::new(),
            });
        }
        for anime in results {
            if near.len() < NEAR && !near.iter().any(|a| a.slug == anime.slug) {
                near.push(anime);
            }
        }
    }
    Ok(SourceMatch { exact: None, near })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sources::{Episode, LangProbe, SeasonInfo};
    use crate::tmdb::Kind;
    use std::sync::Mutex;

    fn anime(slug: &str, name: &str) -> AnimeResult {
        AnimeResult {
            name: name.into(),
            slug: slug.into(),
        }
    }

    fn id(id: u64) -> Id {
        Id { kind: Kind::Tv, id }
    }

    fn title(number: u64, name: &str, original: &str) -> Title {
        Title {
            id: id(number),
            name: name.into(),
            original_name: original.into(),
            year: None,
            overview: String::new(),
            poster: None,
            score: 0.0,
        }
    }

    fn summary(lines: &[Line]) -> Vec<(Option<&str>, Option<u64>)> {
        let slug = |line: &'_ Line| line.source.as_ref().map(|s| s.slug.clone());
        lines
            .iter()
            .map(|l| {
                (
                    slug(l).map(|s| &*s.leak()),
                    l.title.as_ref().map(|t| t.id.id),
                )
            })
            .collect()
    }

    #[test]
    fn the_same_title_makes_one_line() {
        let source = [anime("re-zero", "Re:Zero"), anime("autre", "Autre")];
        let titles = [
            title(1, "Pokémon", "x"),
            title(2, "Re-Zéro", "y"),
            title(3, "z", "AUTRE"),
        ];
        let lines = merge(&source, &titles, &Choices::default());
        assert_eq!(
            summary(&lines),
            [
                (Some("re-zero"), Some(2)),
                (Some("autre"), Some(3)),
                (None, Some(1))
            ]
        );
    }

    #[test]
    fn namesakes_stay_apart() {
        let source = [anime("fb", "Fruits Basket")];
        let titles = [
            title(1, "Fruits Basket", "a"),
            title(2, "Fruits Basket", "b"),
        ];
        let lines = merge(&source, &titles, &Choices::default());
        assert_eq!(
            summary(&lines),
            [(Some("fb"), None), (None, Some(1)), (None, Some(2))]
        );
        let source = [anime("a", "X"), anime("b", "x")];
        let lines = merge(&source, &[title(1, "X", "")], &Choices::default());
        assert_eq!(lines.len(), 3);
        // Nothing left once normalized: not a common title.
        assert_eq!(
            merge(
                &[anime("a", "!!")],
                &[title(1, "??", "")],
                &Choices::default()
            )
            .len(),
            2
        );
    }

    #[test]
    fn a_choice_wins_over_the_names() {
        let source = [anime("fb", "Fruits Basket")];
        let titles = [title(1, "Fruits Basket", "a"), title(2, "Autre", "b")];
        let mut choices = Choices::default();
        choices.set("fb", "Fruits Basket", Some(id(2)), 1);
        assert_eq!(
            summary(&merge(&source, &titles, &choices))[0],
            (Some("fb"), Some(2))
        );
        choices.set("fb", "Fruits Basket", None, 2);
        assert_eq!(
            summary(&merge(&source, &titles, &choices))[0],
            (Some("fb"), None)
        );
    }

    #[test]
    fn a_title_belongs_to_the_last_anime_it_was_given_to() {
        let mut choices = Choices::default();
        choices.assign(&anime("a", "A"), id(1), 1);
        assert_eq!(choices.source_of(id(1)), Some(anime("a", "A")));
        choices.assign(&anime("b", "B"), id(1), 2);
        assert_eq!(choices.source_of(id(1)), Some(anime("b", "B")));
        assert_eq!(choices.get("a").unwrap().title, None);
        // A folder without a source cannot be opened on the source.
        choices.set("local:c", "C", Some(id(3)), 3);
        assert_eq!(choices.source_of(id(3)), None);
    }

    #[test]
    fn the_last_choice_wins_when_two_animes_have_the_same_title() {
        let mut choices = Choices::default();
        choices.set("a", "A", Some(id(1)), 1);
        choices.set("b", "B", Some(id(1)), 2);
        assert_eq!(choices.source_of(id(1)), Some(anime("b", "B")));
    }

    #[test]
    fn the_latest_choice_of_two_windows_is_kept() {
        let (mut mine, mut theirs) = (Choices::default(), Choices::default());
        mine.set("a", "A", Some(id(1)), 5);
        mine.set("b", "B", Some(id(1)), 1);
        theirs.set("a", "A", Some(id(2)), 1);
        theirs.set("b", "B", None, 5);
        theirs.set("c", "C", Some(id(3)), 1);
        mine.merge(theirs);
        let titles = ["a", "b", "c"].map(|key| mine.get(key).unwrap().title);
        assert_eq!(titles, [Some(id(1)), None, Some(id(3))]);
    }

    /// Answers `(query, results)`, and an error to anything else.
    struct Fake(Vec<(&'static str, Vec<AnimeResult>)>, Mutex<Vec<String>>);

    impl Source for Fake {
        fn search(&self, query: &str) -> Result<Vec<AnimeResult>> {
            self.1.lock().unwrap().push(query.into());
            let found = self.0.iter().find(|(q, _)| *q == query);
            found
                .map(|(_, r)| r.clone())
                .ok_or(anyhow::anyhow!("bloqué"))
        }
        fn get_seasons(&self, _: &AnimeResult) -> Result<Vec<SeasonInfo>> {
            unreachable!()
        }
        fn probe_langs(&self, _: &AnimeResult, _: &SeasonInfo) -> Result<LangProbe> {
            unreachable!()
        }
        fn page(&self, _: &AnimeResult, _: Option<(&str, &str)>) -> String {
            unreachable!()
        }

        fn get_episodes(&self, _: &AnimeResult, _: &str, _: &str) -> Result<Vec<Episode>> {
            unreachable!()
        }
    }

    fn names(list: &[&str]) -> Vec<String> {
        list.iter().map(|n| n.to_string()).collect()
    }

    #[test]
    fn another_name_finds_the_anime_on_the_source() {
        let near = anime("junior", "Titans Junior High");
        let snk = anime("snk", "Shingeki no Kyojin");
        let fake = Fake(
            vec![
                ("L'Attaque des Titans", vec![near.clone()]),
                ("Shingeki No Kyojin", vec![snk.clone(), near.clone()]),
            ],
            Mutex::default(),
        );
        let all = names(&[
            "L'Attaque des Titans",
            "進撃の巨人",
            "l'attaque des titans",
            "Shingeki No Kyojin",
            "Encore",
        ]);
        let found = find_on_source(&fake, &all).unwrap();
        assert_eq!(found.exact, Some(snk));
        // Neither the Japanese name nor a repetition is worth a request.
        assert_eq!(
            fake.1.lock().unwrap()[..],
            ["L'Attaque des Titans", "Shingeki No Kyojin"]
        );
    }

    #[test]
    fn close_results_are_listed_without_choosing() {
        let list = vec![anime("a", "Titans A"), anime("b", "Titans B")];
        let fake = Fake(
            vec![("Titans", list.clone()), ("Titanen", list.clone())],
            Mutex::default(),
        );
        let found = find_on_source(&fake, &names(&["Titans", "Titanen"])).unwrap();
        assert_eq!(
            found,
            SourceMatch {
                exact: None,
                near: list
            }
        );
        let twins = vec![anime("a", "Titans"), anime("b", "titans")];
        let fake = Fake(vec![("Titans", twins.clone())], Mutex::default());
        let found = find_on_source(&fake, &names(&["Titans"])).unwrap();
        assert_eq!(
            found,
            SourceMatch {
                exact: None,
                near: twins
            }
        );
    }

    #[test]
    fn a_blocked_source_is_an_error_not_an_absence() {
        let fake = Fake(vec![], Mutex::default());
        assert!(find_on_source(&fake, &names(&["Titans"])).is_err());
    }
}
