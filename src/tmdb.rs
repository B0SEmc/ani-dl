//! Information about animes, from The Movie Database (TMDB).

use crate::naming::{normalize_title, season_title};
use anyhow::{Context, Result, anyhow, bail};
use chrono::{Days, NaiveDate};
use reqwest::StatusCode;
use reqwest::blocking::Client as Http;
use reqwest::header::RETRY_AFTER;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashSet;
use std::fmt;
use std::path::Path;
use std::thread;
use std::time::Duration;

const BASE_URL: &str = "https://api.themoviedb.org";
const TOKEN_VARIABLE: &str = "TMDB_TOKEN";
const TOKEN_FILE: &str = "tmdb_token";
const ANIMATION: u64 = 16;
const TIMEOUT: Duration = Duration::from_secs(15);
const ATTEMPTS: u32 = 3;
const LONGEST_WAIT: u64 = 10;
/// Titles whose other names are checked when none is identical.
pub const CHECKED: usize = 3;
/// A series is trending if an episode aired during these days.
const TRENDING_DAYS: u64 = 90;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Tv,
    Movie,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Id {
    pub kind: Kind,
    pub id: u64,
}

/// What a list of results tells about a series or a movie.
#[derive(Debug, Clone, PartialEq)]
pub struct Title {
    pub id: Id,
    pub name: String,
    pub original_name: String,
    pub year: Option<String>,
    pub overview: String,
    pub poster: Option<String>,
    /// Out of 10; 0 without votes.
    pub score: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Sheet {
    pub title: Title,
    pub genres: Vec<String>,
    /// Included in a subscription, or free.
    pub streaming: Vec<String>,
    /// To rent or buy.
    pub purchase: Vec<String>,
    /// Every known name, the French one first.
    pub names: Vec<String>,
}

/// Access key. Never displayed, even in debug output.
#[derive(Clone, PartialEq)]
pub struct Token(String);

impl fmt::Debug for Token {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str("Token(…)")
    }
}

impl Token {
    /// Check a key typed by the user.
    pub fn parse(text: &str) -> Result<Self> {
        let text = text.trim();
        if text.len() == 32 && text.bytes().all(|b| b.is_ascii_hexdigit()) {
            bail!("C'est la clé courte : copie plutôt le « jeton d'accès en lecture à l'API »");
        }
        if text.is_empty() || !text.bytes().all(|b| b.is_ascii_graphic()) {
            bail!("Ce n'est pas un jeton TMDB valide");
        }
        Ok(Self(text.into()))
    }

    pub fn in_environment() -> bool {
        std::env::var(TOKEN_VARIABLE).is_ok_and(|text| !text.trim().is_empty())
    }

    /// From the environment, or else from the settings folder.
    pub fn find(folder: &Path) -> Result<Option<Self>> {
        match std::env::var(TOKEN_VARIABLE) {
            Ok(text) if !text.trim().is_empty() => {
                Self::parse(&text).map(Some).context(TOKEN_VARIABLE)
            }
            _ => Self::load(folder),
        }
    }

    fn load(folder: &Path) -> Result<Option<Self>> {
        let path = folder.join(TOKEN_FILE);
        let context = || format!("Clé TMDB illisible dans {}", path.display());
        match std::fs::read_to_string(&path) {
            Ok(text) => Self::parse(&text).map(Some).with_context(context),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e).with_context(context),
        }
    }

    pub fn save(&self, folder: &Path) -> Result<()> {
        let write = || -> std::io::Result<()> {
            std::fs::create_dir_all(folder)?;
            // Readable by its owner only, from its creation.
            let mut file = tempfile::NamedTempFile::new_in(folder)?;
            std::io::Write::write_all(&mut file, self.0.as_bytes())?;
            file.persist(folder.join(TOKEN_FILE))?;
            Ok(())
        };
        write().with_context(|| format!("Écriture dans {} impossible", folder.display()))
    }
}

pub struct Client {
    http: Http,
    base: String,
    token: Token,
    country: String,
}

impl Client {
    pub fn new(base: &str, token: Token, country: &str) -> Result<Self> {
        Ok(Self {
            http: Http::builder().timeout(TIMEOUT).build()?,
            base: base.trim_end_matches('/').into(),
            token,
            country: country.to_uppercase(),
        })
    }

    /// `TMDB_BASE_URL` replaces the real address, for tests.
    pub fn connect(token: Token, country: &str) -> Result<Self> {
        let base = std::env::var("TMDB_BASE_URL").unwrap_or_else(|_| BASE_URL.into());
        Self::new(&base, token, country)
    }

    /// Is the key accepted?
    pub fn check(&self) -> Result<()> {
        self.get("authentication", &[]).map(|_| ())
    }

    pub fn search(&self, query: &str) -> Result<Vec<Title>> {
        let answer = self.get(
            "search/multi",
            &[("query", query), ("include_adult", "false")],
        )?;
        let animated = list(&answer["results"])
            .filter(|item| list(&item["genre_ids"]).any(|genre| genre.as_u64() == Some(ANIMATION)));
        Ok(animated
            .filter_map(|item| {
                let kind = match item["media_type"].as_str()? {
                    "tv" => Kind::Tv,
                    "movie" => Kind::Movie,
                    _ => return None,
                };
                title(item, kind)
            })
            .collect())
    }

    /// Japanese animated series of the moment, the most popular first.
    pub fn trending(&self, today: NaiveDate) -> Result<Vec<Title>> {
        let since = today - Days::new(TRENDING_DAYS);
        let answer = self.get(
            "discover/tv",
            &[
                ("with_genres", &ANIMATION.to_string()),
                ("with_original_language", "ja"),
                ("air_date.gte", &since.to_string()),
                ("air_date.lte", &today.to_string()),
                ("sort_by", "popularity.desc"),
                ("include_adult", "false"),
            ],
        )?;
        Ok(list(&answer["results"])
            .filter_map(|item| title(item, Kind::Tv))
            .collect())
    }

    pub fn sheet(&self, id: Id) -> Result<Sheet> {
        let kind = match id.kind {
            Kind::Tv => "tv",
            Kind::Movie => "movie",
        };
        let more = "watch/providers,alternative_titles,translations";
        let answer = self.get(
            &format!("{kind}/{}", id.id),
            &[("append_to_response", more)],
        )?;
        let mut title = title(&answer, id.kind).context("Réponse de TMDB inattendue")?;

        let translation = |lang: &str| {
            list(&answer["translations"]["translations"])
                .find(|t| t["iso_639_1"] == lang)
                .map_or(&Value::Null, |t| &t["data"])
        };
        let english = translation("en");
        if title.overview.is_empty() {
            title.overview = text(english, &["overview"]);
        }

        let mut names = vec![title.name.clone(), title.original_name.clone()];
        names.extend([translation("fr"), english].map(|t| text(t, &["name", "title"])));
        let others = &answer["alternative_titles"];
        let mut others: Vec<_> = list(&others["results"])
            .chain(list(&others["titles"]))
            .collect();
        // The source mostly uses Japanese names, in our alphabet.
        others.sort_by_key(|other| match other["iso_3166_1"].as_str() {
            Some("JP") => 0,
            Some("FR" | "US") => 1,
            _ => 2,
        });
        names.extend(others.iter().map(|other| text(other, &["title"])));

        let offers = &answer["watch/providers"]["results"][&self.country];
        let providers = |ways: &[&str]| {
            let all = ways.iter().flat_map(|way| list(&offers[*way]));
            distinct(all.map(|p| text(p, &["provider_name"])).collect())
        };
        Ok(Sheet {
            genres: list(&answer["genres"])
                .map(|genre| text(genre, &["name"]))
                .collect(),
            streaming: providers(&["flatrate", "free", "ads"]),
            purchase: providers(&["rent", "buy"]),
            names: distinct(names),
            title,
        })
    }

    /// The only anime with this name, if there is no doubt.
    pub fn identify(&self, name: &str) -> Result<Option<Sheet>> {
        let mut found = self.named(name, false)?;
        // All the seasons of a series are together.
        if let Some((series, _)) = season_title(name).filter(|_| found.is_empty()) {
            found = self.named(series, true)?;
        }
        match (found.pop(), found.is_empty()) {
            (Some((_, Some(sheet))), true) => Ok(Some(sheet)),
            (Some((id, None)), true) => self.sheet(id).map(Some),
            _ => Ok(None),
        }
    }

    /// Titles with this name, among the first results. With their sheet, if it
    /// had to be read.
    fn named(&self, name: &str, series: bool) -> Result<Vec<(Id, Option<Sheet>)>> {
        let wanted = normalize_title(name);
        if wanted.is_empty() {
            return Ok(vec![]);
        }
        let mut titles = self.search(name)?;
        titles.retain(|title| !series || title.id.kind == Kind::Tv);
        let same = titles.iter().filter(|title| title.is_named(&wanted));
        let same: Vec<_> = same.map(|title| (title.id, None)).collect();
        if !same.is_empty() {
            return Ok(same);
        }
        let mut found = Vec::new();
        for title in titles.iter().take(CHECKED) {
            let sheet = self.sheet(title.id)?;
            let mut names = sheet.names.iter();
            if names.any(|name| normalize_title(name) == wanted) {
                found.push((title.id, Some(sheet)));
            }
        }
        Ok(found)
    }

    /// Does another title have this name?
    pub fn has_namesake(&self, name: &str, id: Id) -> Result<bool> {
        let wanted = normalize_title(name);
        let titles = self.search(name)?;
        Ok(titles.iter().any(|t| t.id != id && t.is_named(&wanted)))
    }

    fn get(&self, path: &str, query: &[(&str, &str)]) -> Result<Value> {
        let mut attempt = 0;
        loop {
            attempt += 1;
            let answer = self
                .http
                .get(format!("{}/3/{path}", self.base))
                .query(&[("language", "fr-FR")])
                .query(query)
                .bearer_auth(&self.token.0)
                .send()
                .map_err(unreachable)?;
            match answer.status() {
                StatusCode::TOO_MANY_REQUESTS if attempt < ATTEMPTS => {
                    let wait = answer
                        .headers()
                        .get(RETRY_AFTER)
                        .and_then(|value| value.to_str().ok()?.parse().ok())
                        .unwrap_or(1 << attempt);
                    thread::sleep(Duration::from_secs(wait.min(LONGEST_WAIT)));
                }
                StatusCode::UNAUTHORIZED => bail!("Clé TMDB refusée (K pour la changer)"),
                status if !status.is_success() => bail!("TMDB a répondu {status}"),
                _ => {
                    let body = answer.bytes().map_err(unreachable)?;
                    return serde_json::from_slice(&body).context("Réponse de TMDB illisible");
                }
            }
        }
    }
}

/// The technical cause would not help the user.
fn unreachable(error: reqwest::Error) -> anyhow::Error {
    if error.is_timeout() {
        anyhow!("TMDB met trop de temps à répondre")
    } else {
        anyhow!("TMDB est injoignable : vérifie ta connexion")
    }
}

impl Title {
    /// `name` must be normalized.
    pub fn is_named(&self, name: &str) -> bool {
        !name.is_empty()
            && [&self.name, &self.original_name]
                .iter()
                .any(|mine| normalize_title(mine) == name)
    }
}

fn title(item: &Value, kind: Kind) -> Option<Title> {
    let id = item["id"].as_u64()?;
    let date = text(item, &["first_air_date", "release_date"]);
    Some(Title {
        id: Id { kind, id },
        name: text(item, &["name", "title"]),
        original_name: text(item, &["original_name", "original_title"]),
        year: date.get(..4).map(Into::into),
        overview: text(item, &["overview"]),
        poster: Some(text(item, &["poster_path"])).filter(|path| !path.is_empty()),
        score: item["vote_average"].as_f64().unwrap_or(0.0),
    })
}

fn list(value: &Value) -> impl Iterator<Item = &Value> {
    value.as_array().into_iter().flatten()
}

/// First of these fields that holds some text.
fn text(value: &Value, fields: &[&str]) -> String {
    let mut texts = fields.iter().filter_map(|field| value[*field].as_str());
    texts.find(|text| !text.is_empty()).unwrap_or("").into()
}

/// Without repetitions nor empty texts, in the same order.
fn distinct(texts: Vec<String>) -> Vec<String> {
    let mut seen = HashSet::new();
    texts
        .into_iter()
        .filter(|text| !text.is_empty() && seen.insert(text.clone()))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_dir::TestDir;
    use crate::test_server::{Response, serve};
    use std::sync::{Arc, Mutex};

    const KEY: &str = "eyJhbGciOi.secret.jeton";

    type Log = Arc<Mutex<Vec<String>>>;

    fn client(answer: impl Fn(&str) -> Response + Send + 'static) -> (Client, Log) {
        let log = Log::default();
        let seen = log.clone();
        let base = serve(move |request| {
            assert_eq!(
                request.header("authorization"),
                Some(&*format!("Bearer {KEY}"))
            );
            assert!(!request.path.contains(KEY));
            seen.lock().unwrap().push(request.path.clone());
            answer(&request.path)
        });
        (
            Client::new(&base, Token::parse(KEY).unwrap(), "FR").unwrap(),
            log,
        )
    }

    fn ok(body: &str) -> Response {
        Response::new(200, body)
    }

    const SEARCH: &str = r#"{"results":[
        {"media_type":"person","id":1,"name":"Frieren"},
        {"media_type":"tv","id":2,"name":"Frieren en vrai","original_name":"x","genre_ids":[18]},
        {"media_type":"tv","id":209867,"name":"Frieren","original_name":"葬送のフリーレン","genre_ids":[16,18],
         "first_air_date":"2023-09-29","overview":"Résumé","vote_average":8.8,"poster_path":"/a.jpg"},
        {"media_type":"movie","id":4,"title":"Your Name","original_title":"君の名は。","genre_ids":[16],
         "release_date":"","overview":"","vote_average":0,"poster_path":null}]}"#;

    #[test]
    fn a_search_keeps_animated_series_and_movies() {
        let (client, log) = client(|_| ok(SEARCH));
        let titles = client.search("frieren & co").unwrap();
        assert_eq!(titles.len(), 2);
        let expected = Title {
            id: Id {
                kind: Kind::Tv,
                id: 209867,
            },
            name: "Frieren".into(),
            original_name: "葬送のフリーレン".into(),
            year: Some("2023".into()),
            overview: "Résumé".into(),
            poster: Some("/a.jpg".into()),
            score: 8.8,
        };
        assert_eq!(titles[0], expected);
        assert_eq!(
            (titles[1].id.kind, titles[1].name.as_str()),
            (Kind::Movie, "Your Name")
        );
        assert_eq!((&titles[1].year, &titles[1].poster), (&None, &None));
        let path = &log.lock().unwrap()[0];
        assert!(path.starts_with("/3/search/multi?"), "{path}");
        assert!(
            path.contains("query=frieren+%26+co") && path.contains("language=fr-FR"),
            "{path}"
        );
    }

    const SHEET: &str = r#"{"id":7,"name":"L'Attaque des Titans","original_name":"進撃の巨人","overview":"",
        "first_air_date":"2013-04-07","vote_average":8.7,"poster_path":"/t.jpg",
        "genres":[{"id":16,"name":"Animation"},{"id":2,"name":"Drame"}],
        "watch/providers":{"results":{
            "US":{"flatrate":[{"provider_name":"Hulu"}]},
            "FR":{"flatrate":[{"provider_name":"Crunchyroll"},{"provider_name":"ADN"}],
                  "free":[{"provider_name":"ADN"}],"ads":[{"provider_name":"Pluto"}],
                  "buy":[{"provider_name":"Apple TV"}],"rent":[{"provider_name":"Apple TV"}]}}},
        "alternative_titles":{"results":[{"iso_3166_1":"JP","title":"Shingeki no Kyojin"}]},
        "translations":{"translations":[
            {"iso_639_1":"de","data":{"name":"Titanen","overview":"Deutsch"}},
            {"iso_639_1":"en","data":{"name":"Attack on Titan","overview":"English text"}}]}}"#;

    #[test]
    fn a_sheet_is_french_with_an_english_overview_if_needed() {
        let (client, log) = client(|_| ok(SHEET));
        let sheet = client
            .sheet(Id {
                kind: Kind::Tv,
                id: 7,
            })
            .unwrap();
        assert_eq!(sheet.title.overview, "English text");
        assert_eq!(sheet.genres, ["Animation", "Drame"]);
        assert_eq!(sheet.streaming, ["Crunchyroll", "ADN", "Pluto"]);
        assert_eq!(sheet.purchase, ["Apple TV"]);
        assert_eq!(sheet.names[..2], ["L'Attaque des Titans", "進撃の巨人"]);
        assert!(sheet.names.contains(&"Shingeki no Kyojin".into()));
        assert!(sheet.names.contains(&"Attack on Titan".into()));
        let path = &log.lock().unwrap()[0];
        assert!(
            path.starts_with("/3/tv/7?") && path.contains("append_to_response="),
            "{path}"
        );
    }

    #[test]
    fn a_movie_sheet_uses_the_names_of_movies() {
        let (client, log) = client(|_| {
            ok(
                r#"{"id":9,"title":"Suzume","original_title":"すずめの戸締まり","release_date":"2022-11-11",
                "overview":"Portes","alternative_titles":{"titles":[{"title":"Suzume no Tojimari"}]}}"#,
            )
        });
        let sheet = client
            .sheet(Id {
                kind: Kind::Movie,
                id: 9,
            })
            .unwrap();
        assert_eq!(
            (sheet.title.name.as_str(), sheet.title.year.as_deref()),
            ("Suzume", Some("2022"))
        );
        assert!(sheet.names.contains(&"Suzume no Tojimari".into()));
        assert!(sheet.streaming.is_empty());
        assert!(log.lock().unwrap()[0].starts_with("/3/movie/9?"));
    }

    #[test]
    fn trends_are_recent_japanese_animation() {
        let (client, log) = client(|_| {
            ok(r#"{"results":[{"id":3,"name":"A","original_name":"A","genre_ids":[16]}]}"#)
        });
        let today = NaiveDate::from_ymd_opt(2026, 12, 22).unwrap();
        assert_eq!(
            client.trending(today).unwrap()[0].id,
            Id {
                kind: Kind::Tv,
                id: 3
            }
        );
        let path = &log.lock().unwrap()[0];
        for part in [
            "/3/discover/tv?",
            "with_genres=16",
            "with_original_language=ja",
            "air_date.gte=2026-09-23",
            "air_date.lte=2026-12-22",
            "sort_by=popularity.desc",
        ] {
            assert!(path.contains(part), "{part} missing in {path}");
        }
    }

    #[test]
    fn an_anime_is_identified_by_one_of_its_other_names() {
        let (client, _) = client(|path| {
            if path.starts_with("/3/search") {
                return ok(
                    r#"{"results":[{"media_type":"tv","id":7,"name":"L'Attaque des Titans","original_name":"進撃の巨人","genre_ids":[16]}]}"#,
                );
            }
            ok(SHEET)
        });
        let sheet = client.identify("Shingeki No Kyojin").unwrap();
        assert_eq!(sheet.unwrap().title.id.id, 7);
        assert_eq!(client.identify("Shingeki no Bahamut").unwrap(), None);
    }

    #[test]
    fn a_season_is_identified_by_the_name_of_its_series() {
        let (client, _) = client(|path| {
            if path.starts_with("/3/search") {
                return ok(
                    r#"{"results":[{"media_type":"tv","id":7,"name":"L'Attaque des Titans","original_name":"進撃の巨人","genre_ids":[16]}]}"#,
                );
            }
            ok(SHEET)
        });
        let found = |name| client.identify(name).unwrap().map(|s| s.title.id.id);
        assert_eq!(found("Shingeki no Kyojin 3"), Some(7));
        assert_eq!(found("L'attaque des titans II"), Some(7));
        assert_eq!(found("Shingeki no Bahamut 2"), None);
    }

    #[test]
    fn a_second_movie_is_not_identified_as_the_first_one() {
        let (client, _) = client(|path| {
            if path.starts_with("/3/movie") {
                return ok(r#"{"id":1,"title":"Toy","original_title":"a"}"#);
            }
            ok(r#"{"results":[
                {"media_type":"movie","id":1,"title":"Toy","original_title":"a","genre_ids":[16]}]}"#)
        });
        assert_eq!(client.identify("Toy 2").unwrap(), None);
    }

    #[test]
    fn a_network_failure_is_short_and_readable() {
        let nobody = Client::new("http://127.0.0.1:1", Token::parse(KEY).unwrap(), "FR").unwrap();
        let error = format!("{:#}", nobody.check().unwrap_err());
        assert_eq!(error, "TMDB est injoignable : vérifie ta connexion");
    }

    #[test]
    fn japanese_names_come_before_those_of_other_countries() {
        let (client, _) = client(|_| {
            ok(
                r#"{"id":7,"name":"A","original_name":"B","alternative_titles":{"results":[
                {"iso_3166_1":"BR","title":"Ataque"},{"iso_3166_1":"FR","title":"Attaque"},
                {"iso_3166_1":"PL","title":"Atak"},{"iso_3166_1":"JP","title":"Shingeki"}]}}"#,
            )
        });
        let id = Id {
            kind: Kind::Tv,
            id: 7,
        };
        let names = client.sheet(id).unwrap().names;
        assert_eq!(names, ["A", "B", "Shingeki", "Attaque", "Ataque", "Atak"]);
    }

    #[test]
    fn a_namesake_is_noticed() {
        let (client, _) = client(|_| {
            ok(r#"{"results":[
                {"media_type":"tv","id":1,"name":"Fruits Basket","original_name":"a","genre_ids":[16]},
                {"media_type":"tv","id":2,"name":"Fruits basket","original_name":"b","genre_ids":[16]},
                {"media_type":"tv","id":3,"name":"Fruits","original_name":"c","genre_ids":[16]}]}"#)
        });
        let id = |id| Id { kind: Kind::Tv, id };
        assert!(client.has_namesake("Fruits Basket", id(1)).unwrap());
        assert!(!client.has_namesake("Fruits", id(3)).unwrap());
    }

    #[test]
    fn two_animes_with_the_same_name_are_not_told_apart() {
        let (client, log) = client(|_| {
            ok(r#"{"results":[
                {"media_type":"tv","id":1,"name":"Fruits Basket","original_name":"a","genre_ids":[16]},
                {"media_type":"tv","id":2,"name":"Fruits Basket","original_name":"b","genre_ids":[16]}]}"#)
        });
        assert_eq!(client.identify("fruits basket").unwrap(), None);
        assert_eq!(log.lock().unwrap().len(), 1);
    }

    #[test]
    fn a_refused_key_is_explained_without_showing_it() {
        let (client, _) = client(|_| Response::new(401, r#"{"status_code":7}"#));
        let error = format!("{:#}", client.check().unwrap_err());
        assert!(error.contains("refusée") && error.contains('K'), "{error}");
        let nobody = Client::new("http://127.0.0.1:1", Token::parse(KEY).unwrap(), "FR").unwrap();
        for error in [
            error,
            format!("{:?}", nobody.check().unwrap_err()),
            format!("{:?}", Token::parse(KEY)),
        ] {
            assert!(!error.contains("secret"), "{error}");
        }
    }

    #[test]
    fn too_many_requests_means_waiting() {
        let count = Mutex::new(0);
        let (client, log) = client(move |_| {
            let mut count = count.lock().unwrap();
            *count += 1;
            match *count {
                1 => Response::new(429, "").with_header("Retry-After", "0"),
                _ => ok(r#"{"success":true}"#),
            }
        });
        client.check().unwrap();
        assert_eq!(log.lock().unwrap().len(), 2);
    }

    #[test]
    fn only_the_long_token_is_accepted() {
        assert_eq!(
            Token::parse(&format!("  {KEY}\n")).unwrap(),
            Token(KEY.into())
        );
        let short = Token::parse("0123456789abcdef0123456789abcdef")
            .unwrap_err()
            .to_string();
        assert!(short.contains("jeton d'accès en lecture"), "{short}");
        assert!(Token::parse("a b").is_err());
        assert!(Token::parse("").is_err());
    }

    #[test]
    fn the_key_is_stored_for_its_owner_only() {
        let dir = TestDir::new();
        let folder = dir.path().join("config");
        assert_eq!(Token::load(&folder).unwrap(), None);
        for key in ["premiere.cle", KEY] {
            Token::parse(key).unwrap().save(&folder).unwrap();
        }
        assert_eq!(Token::load(&folder).unwrap(), Some(Token(KEY.into())));
        assert_eq!(std::fs::read_dir(&folder).unwrap().count(), 1);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = folder
                .join(TOKEN_FILE)
                .metadata()
                .unwrap()
                .permissions()
                .mode();
            assert_eq!(mode & 0o777, 0o600);
        }
    }
}
