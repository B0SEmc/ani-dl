//! Which anime of the source is which title on TMDB.

use crate::library::LOCAL;
use crate::naming::{bare_title, normalize_title, season_title};
use crate::sources::catalog::Catalog;
use crate::sources::{AnimeResult, Site, Source};
use crate::tmdb::{Id, Kind, Title};
use anyhow::Result;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap, HashSet};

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

    /// This title is this anime, and no other one of the same site.
    pub fn assign(&mut self, anime: &AnimeResult, title: Id, now: i64) {
        for (key, choice) in &mut self.0 {
            let same_site = !key.starts_with(LOCAL) && Site::of(key) == anime.site();
            if choice.title == Some(title) && same_site {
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

/// Results of the sites first, with their title when there is no doubt, then
/// the titles found on TMDB only. Each site may have its own copy of a title.
///
/// `other_names`: the normalized names of some titles, French or not.
pub fn merge(
    source: &[AnimeResult],
    titles: &[Title],
    other_names: &HashMap<Id, HashSet<String>>,
    choices: &Choices,
) -> Vec<Line> {
    let named = |name: &str, series: bool| {
        let name = normalize_title(name);
        let titles = || titles.iter().filter(|t| !series || t.id.kind == Kind::Tv);
        let mut same: Vec<_> = titles().filter(|t| t.is_named(&name)).collect();
        if same.is_empty() {
            let others = |id| {
                other_names
                    .get(id)
                    .is_some_and(|names| names.contains(&name))
            };
            same = titles().filter(|t| others(&t.id)).collect();
        }
        same
    };
    let names: Vec<String> = source.iter().map(|a| normalize_title(&a.name)).collect();
    let mut used = HashSet::new();
    let mut lines = Vec::new();
    for (anime, name) in source.iter().zip(&names) {
        // A dubbed version has the same title as the original one.
        let bare = bare_title(&anime.name);
        let dubbed = normalize_title(bare) != *name;
        let mut season = 1;
        let title = match choices.get(&anime.slug) {
            Some(choice) => titles.iter().find(|t| Some(t.id) == choice.title),
            None => {
                let mut same = named(bare, false);
                // TMDB has all the seasons of a series together.
                if let Some((series, number)) = season_title(bare).filter(|_| same.is_empty()) {
                    same = named(series, true);
                    season = number;
                }
                let twins = source.iter().zip(&names);
                let twins = twins.filter(|(a, n)| a.site() == anime.site() && *n == name);
                let alone = twins.count() == 1;
                same.pop().filter(|_| alone && same.is_empty())
            }
        };
        let title = title.filter(|t| used.insert((t.id, anime.site(), dubbed, season)));
        lines.push(Line {
            source: Some(anime.clone()),
            title: title.cloned(),
        });
    }
    let used: HashSet<Id> = used.into_iter().map(|(id, ..)| id).collect();
    let others = titles.iter().filter(|t| !used.contains(&t.id));
    lines.extend(others.map(|title| Line {
        source: None,
        title: Some(title.clone()),
    }));
    lines
}

/// Look for a title on every site.
pub fn find(catalog: &Catalog, names: &[String]) -> Result<SourceMatch> {
    let answers = catalog.ask_all(|source| find_on_source(source, names));
    let (mut near, mut failure) = (vec![], None);
    // anime-sama has all the seasons of a title together, like TMDB.
    for (_, answer) in answers.into_iter().rev() {
        match answer {
            Ok(found) if found.exact.is_some() => return Ok(found),
            Ok(found) => near.extend(found.near),
            Err(e) => failure = Some(e),
        }
    }
    match failure {
        Some(e) if near.is_empty() => Err(e),
        _ => Ok(SourceMatch { exact: None, near }),
    }
}

/// Look for a title on one site, under each of its names.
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
        let lines = merge(&source, &titles, &HashMap::new(), &Choices::default());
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
        let lines = merge(&source, &titles, &HashMap::new(), &Choices::default());
        assert_eq!(
            summary(&lines),
            [(Some("fb"), None), (None, Some(1)), (None, Some(2))]
        );
        let source = [anime("a", "X"), anime("b", "x")];
        let lines = merge(
            &source,
            &[title(1, "X", "")],
            &HashMap::new(),
            &Choices::default(),
        );
        assert_eq!(lines.len(), 3);
        // Nothing left once normalized: not a common title.
        assert_eq!(
            merge(
                &[anime("a", "!!")],
                &[title(1, "??", "")],
                &HashMap::new(),
                &Choices::default()
            )
            .len(),
            2
        );
    }

    #[test]
    fn each_site_and_each_language_can_have_the_title() {
        let source = [
            anime("voiranime:n", "Naruto"),
            anime("voiranime:n-vf", "Naruto (VF)"),
            anime("naruto", "Naruto"),
        ];
        let lines = merge(
            &source,
            &[title(1, "Naruto", "")],
            &HashMap::new(),
            &Choices::default(),
        );
        assert_eq!(
            summary(&lines),
            [
                (Some("voiranime:n"), Some(1)),
                (Some("voiranime:n-vf"), Some(1)),
                (Some("naruto"), Some(1))
            ]
        );
        // Choosing it on a site changes nothing on the other one.
        let mut choices = Choices::default();
        choices.assign(&source[2], id(1), 1);
        choices.assign(&source[0], id(1), 2);
        choices.assign(&source[1], id(1), 3);
        let titles = source.map(|a| choices.get(&a.slug).unwrap().title);
        assert_eq!(titles, [None, Some(id(1)), Some(id(1))]);
    }

    #[test]
    fn a_title_is_found_on_any_site() {
        use crate::sources::catalog::tests::catalog;
        let (voir, sama) = (anime("voiranime:t", "Titans"), anime("t", "titans"));
        let other = anime("o", "Titans Junior");
        let find = |voir, sama| find(&catalog(voir, sama), &names(&["Titans"]));
        let exact = |found: Result<SourceMatch>| found.unwrap().exact;
        let both = find(Some(vec![voir.clone()]), Some(vec![sama.clone()]));
        assert_eq!(exact(both), Some(sama));
        let one = find(Some(vec![voir.clone()]), Some(vec![other.clone()]));
        assert_eq!(exact(one), Some(voir.clone()));
        assert_eq!(exact(find(Some(vec![voir.clone()]), None)), Some(voir));
        let near = find(None, Some(vec![other.clone()])).unwrap().near;
        assert_eq!(near, [other]);
        // Not found on a site, but the other one could not tell.
        assert!(find(Some(vec![]), None).is_err());
    }

    #[test]
    fn a_choice_wins_over_the_names() {
        let source = [anime("fb", "Fruits Basket")];
        let titles = [title(1, "Fruits Basket", "a"), title(2, "Autre", "b")];
        let mut choices = Choices::default();
        choices.set("fb", "Fruits Basket", Some(id(2)), 1);
        assert_eq!(
            summary(&merge(&source, &titles, &HashMap::new(), &choices))[0],
            (Some("fb"), Some(2))
        );
        choices.set("fb", "Fruits Basket", None, 2);
        assert_eq!(
            summary(&merge(&source, &titles, &HashMap::new(), &choices))[0],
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

    fn known_as(number: u64, names: &[&str]) -> HashMap<Id, HashSet<String>> {
        let names = names.iter().map(|name| normalize_title(name)).collect();
        HashMap::from([(id(number), names)])
    }

    #[test]
    fn a_title_is_recognized_by_its_other_names_and_seasons() {
        let source = [
            anime("voiranime:f2-vf", "Sousou no Frieren 2 (VF)"),
            anime("voiranime:f2", "Sousou no Frieren 2"),
            anime("voiranime:f", "Sousou no Frieren"),
            anime("frieren", "Frieren"),
        ];
        let titles = [
            title(1, "Frieren", "葬送のフリーレン"),
            title(2, "Autre", "x"),
        ];
        let names = known_as(1, &["Frieren", "Sousou no Frieren"]);
        let lines = merge(&source, &titles, &names, &Choices::default());
        assert_eq!(
            summary(&lines),
            [
                (Some("voiranime:f2-vf"), Some(1)),
                (Some("voiranime:f2"), Some(1)),
                (Some("voiranime:f"), Some(1)),
                (Some("frieren"), Some(1)),
                (None, Some(2)),
            ]
        );
    }

    #[test]
    fn another_name_is_not_enough_when_there_is_a_doubt() {
        let source = [anime("voiranime:x", "X")];
        let titles = [title(1, "A", "a"), title(2, "B", "b")];
        let mut names = known_as(1, &["X"]);
        names.extend(known_as(2, &["X"]));
        let lines = merge(&source, &titles, &names, &Choices::default());
        assert_eq!(lines[0].title, None);
        // The main name of a title wins.
        let titles = [title(1, "X", "a"), title(2, "B", "b")];
        let lines = merge(&source, &titles, &names, &Choices::default());
        assert_eq!(summary(&lines)[0], (Some("voiranime:x"), Some(1)));
    }

    #[test]
    fn the_second_movie_is_not_the_first_one() {
        let mut movie = title(1, "Toy", "t");
        movie.id.kind = Kind::Movie;
        let find = |titles: &[Title]| {
            let source = [anime("voiranime:t", "Toy 2")];
            merge(&source, titles, &HashMap::new(), &Choices::default())[0]
                .title
                .as_ref()
                .map(|t| t.id.id)
        };
        assert_eq!(find(&[movie]), None);
        assert_eq!(find(&[title(3, "Toy", "t")]), Some(3));
        assert_eq!(
            find(&[title(3, "Toy", "t"), title(4, "Toy 2", "u")]),
            Some(4)
        );
    }
}
