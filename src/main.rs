mod app;
mod cloudflare;
mod config;
mod doctor;
mod downloads;
mod folders;
mod format;
mod hosts;
mod library;
mod matching;
mod naming;
mod player;
mod posters;
mod process;
mod progress;
mod runtime;
mod settings;
mod sources;
mod store;
#[cfg(test)]
mod test_dir;
#[cfg(test)]
mod test_server;
mod tmdb;
mod ui;

use app::Start;
use std::io::{IsTerminal, stdin, stdout};
use std::process::ExitCode;

const USAGE: &str = "\
ani-dl : parcourir, regarder et télécharger des animes en VF et VOSTFR

Utilisation :
  ani-dl             ouvrir l'application
  ani-dl <titre>     chercher un anime (« ani-dl -- continue » pour le mot « continue »)
  ani-dl continue    reprendre le dernier épisode commencé
  ani-dl doctor      vérifier mpv, yt-dlp, la source et les réglages
  ani-dl --help      afficher cette aide
  ani-dl --version   afficher la version";

#[derive(Debug, PartialEq)]
enum Command {
    Open(Start),
    Doctor,
    Help,
    Version,
    Unknown,
}

fn parse(args: &[&str]) -> Command {
    match args {
        [] => Command::Open(Start::Home),
        ["--help" | "-h", ..] => Command::Help,
        ["--version" | "-V"] => Command::Version,
        ["doctor"] => Command::Doctor,
        ["continue"] => Command::Open(Start::Continue),
        ["--"] => Command::Open(Start::Home),
        ["--", title @ ..] => Command::Open(Start::Search(title.join(" "))),
        [option, ..] if option.starts_with('-') => Command::Unknown,
        title => Command::Open(Start::Search(title.join(" "))),
    }
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args_os()
        .skip(1)
        .map(|arg| arg.to_string_lossy().into_owned())
        .collect();
    let command = parse(&args.iter().map(String::as_str).collect::<Vec<_>>());
    let done = |ok| {
        if ok {
            ExitCode::SUCCESS
        } else {
            ExitCode::FAILURE
        }
    };
    match command {
        Command::Open(start) if stdin().is_terminal() && stdout().is_terminal() => {
            let result = runtime::run(start);
            if let Err(e) = &result {
                eprintln!("{e:#}");
            }
            done(result.is_ok())
        }
        Command::Open(Start::Home) | Command::Help => {
            println!("{USAGE}");
            ExitCode::SUCCESS
        }
        Command::Open(_) => {
            eprintln!("ani-dl a besoin d'un terminal pour s'ouvrir.");
            ExitCode::FAILURE
        }
        Command::Version => {
            println!("ani-dl {}", env!("CARGO_PKG_VERSION"));
            ExitCode::SUCCESS
        }
        Command::Doctor => done(doctor::run()),
        Command::Unknown => {
            eprintln!("Option inconnue : {}\n\n{USAGE}", args.join(" "));
            ExitCode::from(2)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_are_a_search_unless_they_are_a_command() {
        let search = |text: &str| Command::Open(Start::Search(text.into()));
        for (line, expected) in [
            ("", Command::Open(Start::Home)),
            ("frieren", search("frieren")),
            ("fire force", search("fire force")),
            ("continue", Command::Open(Start::Continue)),
            ("-- continue", search("continue")),
            ("-- -x", search("-x")),
            ("continue naruto", search("continue naruto")),
            ("doctor", Command::Doctor),
            ("--help", Command::Help),
            ("--frieren", Command::Unknown),
        ] {
            let args: Vec<&str> = line.split_whitespace().collect();
            assert_eq!(parse(&args), expected, "{line}");
        }
    }

    /// MAJOR.MINOR.PATCH, and every version says what it changes.
    #[test]
    fn the_version_is_semantic_and_in_the_changelog() {
        let version = env!("CARGO_PKG_VERSION");
        let core = version.split(['-', '+']).next().unwrap_or_default();
        let numbers: Vec<_> = core.split('.').map(str::parse::<u32>).collect();
        assert_eq!(numbers.len(), 3, "{version}");
        assert!(numbers.iter().all(Result::is_ok), "{version}");
        let changelog = include_str!("../CHANGELOG.md");
        let latest = changelog
            .lines()
            .find(|line| line.starts_with("## [") && !line.contains("Unreleased"));
        let latest = latest.unwrap_or_default();
        assert!(latest.starts_with(&format!("## [{version}]")), "{latest}");
    }
}
