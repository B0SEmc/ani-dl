//! `ani-dl doctor`: check what the app depends on.

use crate::sources::voir_anime;
use crate::tmdb::{Client, Token};
use crate::{cloudflare, config, posters, settings, ui};
use ratatui_image::picker::ProtocolType;
use std::io::{ErrorKind, IsTerminal};
use std::path::Path;
use std::process::{Command, Stdio};

#[derive(Debug, PartialEq)]
pub enum Tool {
    Ok(String),
    Missing,
    /// Installed, but unable to start.
    Broken(String),
}

/// Start the tool for real: an installed program can still be unusable.
pub fn check_tool(program: &Path) -> Tool {
    let output = match Command::new(program)
        .arg("--version")
        .stdin(Stdio::null())
        .output()
    {
        Ok(output) => output,
        Err(e) if e.kind() == ErrorKind::NotFound => return Tool::Missing,
        Err(e) => return Tool::Broken(e.to_string()),
    };
    let first_line = |bytes: &[u8]| {
        let text = String::from_utf8_lossy(bytes);
        text.lines()
            .map(str::trim)
            .find(|l| !l.is_empty())
            .map(str::to_string)
    };
    if output.status.success() {
        Tool::Ok(first_line(&output.stdout).unwrap_or_default())
    } else {
        let reason = first_line(&output.stderr).or_else(|| first_line(&output.stdout));
        Tool::Broken(reason.unwrap_or_else(|| output.status.to_string()))
    }
}

/// Print every check with its remedy. `false` if a required tool is unusable.
pub fn run() -> bool {
    let mut usable = true;
    for name in ["mpv", "yt-dlp"] {
        let command = |action: &str| match std::env::consts::OS {
            "macos" => format!("brew {action} {name}"),
            "windows" => format!("scoop {action} {name}"),
            _ => format!("réinstalle le paquet {name} de ta distribution"),
        };
        match check_tool(Path::new(name)) {
            Tool::Ok(version) => println!("✓ {name} : {version}"),
            Tool::Missing => {
                usable = false;
                println!("✗ {name} : introuvable\n    → {}", command("install"));
            }
            Tool::Broken(reason) => {
                usable = false;
                let action = if cfg!(windows) { "update" } else { "reinstall" };
                println!(
                    "✗ {name} : installé mais ne démarre pas ({reason})\n    → {}",
                    command(action)
                );
            }
        }
    }

    match config::resolve_base_url() {
        Ok(mirror) => {
            println!("✓ anime-sama : {}", mirror.url);
            if let Some(notice) = mirror.notice {
                println!("    {}", notice.replace('\n', "\n    "));
            }
        }
        Err(e) => println!(
            "✗ anime-sama : {}",
            format!("{e:#}").replace('\n', "\n    ")
        ),
    }
    match voir_anime::find_domain() {
        Ok(url) => println!("✓ voiranime : {url}"),
        Err(e) => println!("✗ voiranime : {}", format!("{e:#}").replace('\n', "\n    ")),
    }

    let folder = settings::config_dir();
    let path = folder.join("config.toml");
    let mut chosen = settings::Settings::default();
    match settings::Settings::load(&path) {
        Ok(found) => {
            let settings = found.unwrap_or_default();
            chosen = settings.clone();
            println!("✓ réglages : {}", path.display());
            for dir in settings.all_dirs() {
                let state = if dir.is_dir() {
                    ""
                } else {
                    " (n'existe pas encore)"
                };
                println!("    dossier : {}{state}", dir.display());
            }
        }
        Err(e) => println!("✗ réglages : {e:#}"),
    }

    let cf_path = cloudflare::CfStore::path();
    let (cf_store, cf_warning) = cloudflare::CfStore::load(&cf_path);
    match cf_warning {
        Some(warning) => println!("✗ Cloudflare : {warning}"),
        None => {
            let hosts = cf_store.hosts();
            if hosts.is_empty() {
                println!(
                    "- Cloudflare : aucun cookie cf_clearance (facultatif)\n    → {}",
                    cf_path.display()
                );
            } else {
                println!("✓ Cloudflare : cookie configuré pour {}", hosts.join(", "));
            }
        }
    }

    let key = Token::find(&folder).and_then(|token| match token {
        Some(token) => Client::connect(token, &chosen.country)?
            .check()
            .map(|()| true),
        None => Ok(false),
    });
    match key {
        Ok(true) => println!("✓ TMDB : clé acceptée"),
        Ok(false) => println!("- TMDB : pas de clé (facultatif)\n    → K dans l'application"),
        Err(e) => println!("✗ TMDB : {e:#}"),
    }
    println!("{}", images(&chosen.images));
    println!("{}", display(&chosen));
    usable
}

fn display(settings: &settings::Settings) -> String {
    let variable = |name: &str| std::env::var(name).ok();
    let color = std::env::var_os("NO_COLOR").is_none_or(|v| v.is_empty());
    let colors = match ui::Depth::detect(color, variable) {
        ui::Depth::Full => "16 millions de couleurs",
        ui::Depth::Indexed => "256 couleurs",
        ui::Depth::None => "sans couleur (NO_COLOR ou terminal limité)",
    };
    let icons = match settings.icons.as_str() {
        "nerd" => "icônes Nerd Font",
        "simple" => "icônes simples",
        _ if ui::detect_icons(variable) => "icônes Nerd Font",
        _ => "icônes simples (pas de Nerd Font trouvée : https://www.nerdfonts.com)",
    };
    format!("✓ affichage : {colors}, {icons}")
}

fn images(setting: &str) -> String {
    if !std::io::stdout().is_terminal() {
        return "- images : à vérifier dans un terminal".into();
    }
    let color = std::env::var_os("NO_COLOR").is_none_or(|v| v.is_empty());
    let how = match posters::picker(setting, color).map(|picker| picker.protocol_type()) {
        None => return "- images : désactivées (réglage « images » ou NO_COLOR)".into(),
        Some(ProtocolType::Kitty) => "protocole kitty",
        Some(ProtocolType::Iterm2) => "protocole iTerm2",
        Some(ProtocolType::Sixel) => "Sixel",
        Some(ProtocolType::Halfblocks) => {
            "blocs de couleur (Ghostty, kitty, iTerm2 ou WezTerm : vraies images)"
        }
    };
    format!("✓ images : {how}")
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use crate::test_dir::TestDir;

    #[test]
    fn tools_are_really_started() {
        let dir = TestDir::new();
        let ok = dir.script(
            "ok",
            "[ \"$1\" = --version ] && echo 'mpv 0.41' && echo suite",
        );
        assert_eq!(check_tool(&ok), Tool::Ok("mpv 0.41".into()));
        let broken = dir.script(
            "broken",
            "echo 'dyld: Library not loaded: x' >&2; echo suite >&2; kill -ABRT $$",
        );
        assert_eq!(
            check_tool(&broken),
            Tool::Broken("dyld: Library not loaded: x".into())
        );
        assert_eq!(check_tool(Path::new("ani-dl-introuvable")), Tool::Missing);
    }
}
