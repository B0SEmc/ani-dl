//! Folder and file names, and title comparison.

use unicode_normalization::UnicodeNormalization;

/// File systems limit names to 255 bytes; a file name holds the anime, the
/// season and the episode.
const MAX_ANIME_BYTES: usize = 120;
const MAX_SEASON_BYTES: usize = 60;

/// Folder name for an anime.
pub fn anime_folder(title: &str) -> String {
    safe_name(&to_title_case(title), MAX_ANIME_BYTES)
}

/// `saison2` gives `S2`; other groups (films, OAV...) use their label.
pub fn season_folder(id: &str, label: &str) -> String {
    match season_number(id, "saison") {
        Some(n) => format!("S{n}"),
        None => safe_name(label, MAX_SEASON_BYTES),
    }
}

/// Source id of a numbered folder: `S2` gives `saison2`.
pub fn season_id(folder: &str) -> Option<String> {
    season_number(folder, "S").map(|n| format!("saison{n}"))
}

/// `2` for `S2`, `None` for `Films`.
pub fn folder_number(folder: &str) -> Option<u32> {
    season_number(folder, "S")
}

fn season_number(name: &str, prefix: &str) -> Option<u32> {
    let digits = name.strip_prefix(prefix)?;
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    digits.parse().ok()
}

/// File name without extension. The language is omitted for VOSTFR.
pub fn file_stem(anime: &str, season: &str, number: u32, lang: &str) -> String {
    let space = if folder_number(season).is_some() {
        ""
    } else {
        " "
    };
    let lang = match lang {
        "vostfr" => String::new(),
        other => format!(" {}", other.to_uppercase()),
    };
    format!("{anime} {season}{space}E{number:02}{lang}")
}

/// Read back a name written by `file_stem`: episode number and language.
pub fn parse_stem(anime: &str, season: &str, stem: &str) -> Option<(u32, String)> {
    let rest = stem.strip_prefix(anime)?.strip_prefix(' ')?;
    let rest = rest.strip_prefix(season)?.trim_start().strip_prefix('E')?;
    let (digits, lang) = rest.split_once(' ').unwrap_or((rest, "VOSTFR"));
    if !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let known = !lang.is_empty()
        && lang
            .bytes()
            .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit());
    known.then_some((digits.parse().ok()?, lang.to_lowercase()))
}

/// Title without what a site or a folder adds after it.
pub fn bare_title(name: &str) -> &str {
    let mut name = name.trim();
    for mark in ["(voiranime)", "(vf)", "(vostfr)"] {
        let start = name.len().saturating_sub(mark.len());
        let end = name.get(start..).filter(|_| start > 0);
        if end.is_some_and(|end| end.eq_ignore_ascii_case(mark)) {
            name = name[..start].trim_end();
        }
    }
    name
}

/// Title of the series, when a season number ends the name: "Overlord 4",
/// "Overlord IV", "Overlord S4" or "Overlord Saison 4".
pub fn season_title(name: &str) -> Option<(&str, u32)> {
    let (title, last) = name.trim().rsplit_once(' ')?;
    let number = match last {
        "II" => 2,
        "III" => 3,
        "IV" => 4,
        // More would rather be a part of the title: Mob Psycho 100.
        _ => match last.trim_start_matches(['S', 's']).as_bytes() {
            [digit @ b'2'..=b'9'] if last.len() <= 2 => u32::from(digit - b'0'),
            _ => return None,
        },
    };
    let title = title.trim_end();
    let words = title.rsplit_once(' ').unwrap_or(("", title));
    let title = match words.1.to_lowercase().as_str() {
        "saison" | "season" => words.0.trim_end_matches([' ', ':', '-']),
        _ => title,
    };
    (!title.is_empty()).then_some((title, number))
}

/// Same result for titles that differ by case, accents, spacing or punctuation.
pub fn normalize_title(title: &str) -> String {
    let letters: String = title
        .to_lowercase()
        .nfd()
        // Latin accents only: Japanese marks change the letter.
        .filter(|c| !('\u{300}'..='\u{36f}').contains(c))
        .nfc()
        .filter(|c| c.is_alphanumeric() || c.is_whitespace())
        .collect();
    letters.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn to_title_case(s: &str) -> String {
    s.split_whitespace()
        .map(|word| {
            let mut chars = word.chars();
            match chars.next() {
                None => String::new(),
                Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// A single, visible folder name valid on macOS, Linux and Windows.
fn safe_name(name: &str, max_bytes: usize) -> String {
    let replaced: String = name
        .chars()
        .map(|c| match c {
            '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' => '-',
            c if c.is_control() => '-',
            c => c,
        })
        .collect();
    let mut name = replaced.trim_matches(['.', ' ']).to_string();
    while name.len() > max_bytes {
        name.pop();
    }
    let name = name.trim_end_matches(['.', ' ']);

    let base = name.split('.').next().unwrap_or("").to_uppercase();
    let numbered = |prefix| {
        base.strip_prefix(prefix).is_some_and(|n: &str| {
            n.len() == 1 && n != "0" && n.bytes().all(|b| b.is_ascii_digit())
        })
    };
    if name.is_empty() {
        "Sans titre".into()
    } else if ["CON", "PRN", "AUX", "NUL"].contains(&base.as_str())
        || numbered("COM")
        || numbered("LPT")
    {
        format!("_{name}")
    } else {
        name.into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbered_seasons_use_the_number_given_by_the_source() {
        assert_eq!(season_folder("saison1", "Saga 1 (East Blue)"), "S1");
        assert_eq!(season_folder("saison12", "Saga 12"), "S12");
    }

    #[test]
    fn other_groups_use_their_label() {
        assert_eq!(season_folder("film", "Films"), "Films");
        assert_eq!(
            season_folder("saison1hs", "Hors-série: A/B"),
            "Hors-série- A-B"
        );
    }

    #[test]
    fn file_names_round_trip() {
        for (season, number, lang, stem) in [
            ("S1", 2, "vostfr", "Naruto S1E02"),
            ("S1", 102, "vf", "Naruto S1E102 VF"),
            ("Films", 1, "vostfr", "Naruto Films E01"),
        ] {
            assert_eq!(file_stem("Naruto", season, number, lang), stem);
            assert_eq!(
                parse_stem("Naruto", season, stem),
                Some((number, lang.into()))
            );
        }
        assert_eq!(parse_stem("Naruto", "S1", "Naruto S1E02.f137"), None);
        assert_eq!(parse_stem("Naruto", "S1", "Vacances"), None);
    }

    #[test]
    fn unsafe_titles_give_a_single_safe_folder() {
        assert_eq!(anime_folder("Fate/stay: night?"), "Fate-stay- Night-");
        assert_eq!(anime_folder("one piece"), "One Piece");
        for title in ["..", ".", "", " / ", "CON", "a\u{0}b\n"] {
            let name = anime_folder(title);
            assert!(
                !name.is_empty() && !name.starts_with('.'),
                "{title:?} -> {name:?}"
            );
            assert!(
                !name.contains(['/', '\\', '\0', '\n']),
                "{title:?} -> {name:?}"
            );
        }
        assert_ne!(anime_folder("CON"), "CON");
        assert!(anime_folder(&"進".repeat(300)).len() <= 120);
    }

    #[test]
    fn titles_compare_without_case_accents_or_punctuation() {
        assert_eq!(normalize_title("Re:Zero"), normalize_title("re-zero"));
        assert_eq!(
            normalize_title("Pokémon : la  ligue"),
            normalize_title("pokemon la ligue")
        );
        assert_ne!(
            normalize_title("Naruto"),
            normalize_title("Naruto Shippuden")
        );
        assert_ne!(normalize_title("が"), normalize_title("か"));
    }

    #[test]
    fn a_season_number_is_told_apart_from_the_title() {
        for (name, expected) in [
            ("Sousou no Frieren 2", Some(("Sousou no Frieren", 2))),
            ("Overlord IV", Some(("Overlord", 4))),
            ("Mob Psycho 100 III", Some(("Mob Psycho 100", 3))),
            ("Kaiju No 8 S2", Some(("Kaiju No 8", 2))),
            ("Dr. Stone Saison 4", Some(("Dr. Stone", 4))),
            ("Dr. Stone: Season 4", Some(("Dr. Stone", 4))),
            ("Mob Psycho 100", None),
            ("Steins;Gate 0", None),
            ("Ranma 1", None),
            ("Akudama", None),
            ("Ao no ii", None),
            ("2", None),
            ("Saison 2", None),
            ("", None),
        ] {
            assert_eq!(season_title(name), expected, "{name}");
        }
    }
}
