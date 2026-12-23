//! The four tabs, and the page of an anime.

use super::empty::{self, CAT, CHEST, GHOST};
use super::theme::{Icon, Theme};
use super::{
    WIDE, bar, bold, draw_list, end_of, logo, message, sheet, spinner, titled, waiting_bar,
    wrapped_height,
};
use crate::app::{App, Branch, Detail, Hit, HomeItem, Kind, Load, Resume, Row};
use crate::downloads::{Download, Status};
use crate::format;
use crate::library::LocalAnime;
use crate::progress::State;
use ratatui::Frame;
use ratatui::crossterm::event::KeyCode;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::Stylize;
use ratatui::text::{Line, Span};
use ratatui::widgets::{Paragraph, Wrap};

const BAR_WIDTH: usize = 16;
/// Room needed by the lists of the home tab under the logo.
const HOME_LIST: u16 = 12;

pub fn home(frame: &mut Frame, area: Rect, app: &App, theme: &Theme) {
    let empty = !app.scanning && app.home_items().next().is_none();
    let companion = empty && !app.tmdb.enabled && area.width + 2 >= WIDE;
    let (mut area, side) = sheet::split(area, app.tmdb.enabled || companion);
    if area.height >= logo::HEIGHT + HOME_LIST && area.width > logo::WIDTH {
        let place = Rect {
            x: area.x + 1,
            width: area.width - 1,
            height: logo::HEIGHT,
            ..area
        };
        logo::draw(frame.buffer_mut(), place, theme);
        area.y += logo::HEIGHT;
        area.height -= logo::HEIGHT;
    }

    enum Entry<'a> {
        Text(Line<'static>),
        Quest(Line<'static>, char),
        Item(usize, HomeItem<'a>),
    }
    let (mut resumes, mut recent, mut trends) = (vec![], vec![], vec![]);
    for (i, item) in app.home_items().enumerate() {
        let section = match item {
            HomeItem::Resume(_) => &mut resumes,
            HomeItem::Recent(_) => &mut recent,
            HomeItem::Trend(_) => &mut trends,
        };
        section.push(Entry::Item(i, item));
    }

    let mut entries = vec![];
    if !resumes.is_empty() {
        let title = theme.section(Icon::Resume, "続き", "Reprendre");
        entries.push(Entry::Text(Line::from(title)));
        entries.extend(resumes);
        entries.push(Entry::Text(Line::default()));
    }
    let text = |line: Line<'static>| Entry::Text(line);
    let title = theme.section(Icon::New, "新着", "Derniers ajouts");
    entries.push(text(Line::from(title)));
    if app.scanning && recent.is_empty() {
        let line = format!("{} Lecture de la bibliothèque…", spinner(theme));
        entries.push(text(Line::from(line)));
    } else if recent.is_empty() {
        let line = "Ta bibliothèque n'attend que toi.";
        entries.push(text(Line::from(line).style(theme.dim())));
        entries.push(text(Line::default()));
        let quests = app.quests();
        entries.push(text(level(
            quests.iter().filter(|q| q.2).count(),
            area.width,
            theme,
        )));
        let quests = quests.into_iter();
        entries.extend(
            quests.map(|(name, key, done)| Entry::Quest(quest(name, key, done, theme), key)),
        );
    }
    let quests = !app.scanning && recent.is_empty();
    entries.extend(recent);
    entries.push(text(Line::default()));
    if app.tmdb.enabled {
        let title = theme.section(Icon::Fire, "人気", "Tendances");
        entries.push(text(Line::from(title)));
        match &app.tmdb.trends {
            Load::Failed(error) => {
                let error = format!("✗ {error}");
                let lines = error.lines().map(|l| Line::from(l.to_string()));
                entries.extend(lines.map(|line| text(line.style(theme.error()))));
                entries.push(text(Line::from("r : réessayer").style(theme.dim())));
            }
            Load::Ready(_) => {}
            _ => entries.push(text(Line::from(spinner(theme)))),
        }
        entries.extend(trends);
    } else if !quests {
        let icon = theme.icon(Icon::Key);
        let line = format!("{icon}K : ajouter une clé TMDB (fiches, affiches, tendances)");
        entries.push(text(Line::from(line).style(theme.dim())));
    }

    let current = |entry: &Entry| matches!(entry, Entry::Item(i, _) if *i == app.home_selected);
    let selected = entries.iter().position(current);
    // Coming back to the first line shows the title above it.
    // Room is left for the marks on both sides.
    let width = usize::from(area.width).saturating_sub(3);
    draw_list(
        frame,
        area,
        theme,
        entries.len(),
        selected,
        |i| match &entries[i] {
            Entry::Text(line) => (line.clone(), None),
            Entry::Quest(line, key) => (line.clone(), Some(Hit::Key(KeyCode::Char(*key)))),
            Entry::Item(i, item) => {
                let line = match item {
                    HomeItem::Resume(resume) => resume_line(resume, width, theme),
                    HomeItem::Recent(anime) => anime_line(app, anime, theme),
                    HomeItem::Trend(title) => sheet::title_line(title, theme),
                };
                (line, Some(Hit::Row(*i)))
            }
        },
    );
    if companion {
        let text = "Je garde la place des affiches et des tendances. Avec une clé TMDB gratuite, je te la laisse.";
        let title = ("ようこそ", "Bienvenue à bord");
        let actions = &[("K", "ajouter la clé TMDB")];
        return empty::draw(frame, side, theme, &CAT, title, text, actions);
    }
    sheet::draw(frame, side, app, theme, 0);
}

/// `NIV. 3  2/4  ━━━━━━──────`
fn level(done: usize, width: u16, theme: &Theme) -> Line<'static> {
    let mut line = theme.section(Icon::Quest, "クエスト", "Quêtes");
    let level = format!("  NIV. {}  ", done + 1);
    line.push(Span::styled(level, theme.warning().bold()));
    line.push(Span::styled(format!("{done}/4  "), theme.dim()));
    if width >= 48 {
        line.extend(bar(done as f64 / 4.0, 12, theme));
    }
    Line::from(line)
}

fn quest(name: &'static str, key: char, done: bool, theme: &Theme) -> Line<'static> {
    let (mark, style) = match done {
        true => (Span::styled("  ✓ ", theme.good()), theme.dim()),
        false => (Span::styled("  □ ", theme.warning()), bold()),
    };
    let dots = "·".repeat(31_usize.saturating_sub(name.chars().count()));
    Line::from(vec![
        mark,
        Span::styled(name, style),
        Span::styled(format!(" {dots} "), theme.dim()),
        Span::styled(key.to_string(), theme.second().bold()),
    ])
}

/// `Naruto S1E02 VF` gives `Naruto` and ` S1E02 VF`.
fn split_episode(title: &str) -> (&str, &str) {
    let number = |text: &str| !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit());
    let is_episode = |word: &str| {
        let (season, episode) = word.split_once('E').unwrap_or_default();
        number(episode) && (season.is_empty() || season.strip_prefix('S').is_some_and(number))
    };
    let mut spaces = title.rmatch_indices(' ').map(|(i, _)| i);
    let found = spaces.find(|i| title[i + 1..].split(' ').next().is_some_and(is_episode));
    let Some(found) = found else {
        return (title, "");
    };
    // `Naruto Films E02`: the group is as useful as the number.
    let start = match title[found + 1..].starts_with('E') {
        true => title[..found].rfind(' ').unwrap_or(found),
        false => found,
    };
    title.split_at(start)
}

fn resume_line(resume: &Resume, width: usize, theme: &Theme) -> Line<'static> {
    let time = match resume.duration > 0.0 {
        true => format!(
            " {} / {}",
            format::position(resume.position),
            format::position(resume.duration)
        ),
        false => format!(" {}", format::position(resume.position)),
    };
    let ratio = resume.position / resume.duration.max(1.0);
    // The episode is at the end of the title: cut the name only.
    let (name, end) = split_episode(&resume.title);
    let room = width.saturating_sub(time.len() + 10);
    let shows_bar = room >= 20 || Span::raw(&resume.title).width() <= room;
    let room = if shows_bar { room } else { room + 9 };
    let mut line = vec![Span::raw(fit(name, end, room))];
    if shows_bar {
        line.push(Span::raw("  "));
        line.extend(bar(ratio, 8, theme));
    }
    line.push(Span::styled(time, theme.warning()));
    Line::from(line)
}

fn anime_line(app: &App, anime: &LocalAnime, theme: &Theme) -> Line<'static> {
    let (seen, total) = app.seen_count(anime);
    let mark = if seen == total {
        Span::styled("✓ ", theme.good())
    } else {
        Span::raw("  ")
    };
    Line::from(vec![
        mark,
        Span::raw(anime.name.clone()),
        Span::styled(format!("  {seen}/{total} vus"), theme.dim()),
    ])
}

/// `│ ├ - S1  3/12 vus`
fn tree_line(app: &App, line: &Branch, theme: &Theme) -> Line<'static> {
    let node = line.node;
    let mut spans = vec![Span::styled(line.guide.clone(), theme.dim())];
    if let Kind::Video(episode) = &node.kind {
        spans.push(state_mark(app.state_in(line), theme));
        match episode {
            Some((number, lang)) => {
                spans.push(Span::raw(format!("Épisode {number}")));
                spans.push(Span::styled(format!("  {lang}"), theme.dim()));
            }
            None => spans.push(Span::raw(node.name.clone())),
        }
        return Line::from(spans);
    }
    let (mark, icon) = match line.open {
        true => ("- ", Icon::Open),
        false => ("+ ", Icon::Folder),
    };
    spans.push(Span::styled(mark, theme.accent()));
    spans.push(Span::styled(theme.icon(icon), theme.second()));
    if node.kind == Kind::Folder {
        // The folders of the library are given in full, the others by name.
        let name = match node.name == node.path.display().to_string() {
            true => format::path(&node.path),
            false => node.name.clone(),
        };
        let plural = if node.videos > 1 { "s" } else { "" };
        spans.push(Span::styled(name, theme.second()));
        let count = match node.videos {
            0 => "  vide".into(),
            videos => format!("  {videos} vidéo{plural}"),
        };
        spans.push(Span::styled(count, theme.dim()));
        return Line::from(spans);
    }
    let (seen, total) = app.seen_in(line);
    spans.push(Span::raw(node.name.clone()));
    spans.push(Span::styled(format!("  {seen}/{total} vus"), theme.dim()));
    if seen == total {
        spans.push(Span::styled(" ✓", theme.good()));
    }
    Line::from(spans)
}

pub fn search(frame: &mut Frame, area: Rect, app: &App, theme: &Theme) {
    let search = &app.search;
    let shown = end_of(&search.input, area.width);
    let mut field = vec![
        Span::styled("❯ ", theme.accent().bold()),
        Span::styled(shown, bold()),
    ];
    if search.focused {
        let on = !theme.motion.awake || (theme.motion.time / 500).is_multiple_of(2);
        field.push(Span::styled(if on { "█" } else { " " }, theme.accent()));
    }
    let loading = !search.waiting.is_empty() || search.titles_loading;
    if loading {
        field.push(Span::styled(format!(" {}", spinner(theme)), theme.second()));
    }
    let mut rest = titled(frame, area, Line::from(field));

    // Either side can fail while the other one answers.
    let sites = search.errors.iter().map(|(site, error)| {
        // The details matter less when the other site has answered.
        let error = match search.answered {
            true => error.lines().next().unwrap_or_default(),
            false => error,
        };
        format!("✗ {} : {}", site.name(), error.trim_end_matches([' ', ':']))
    });
    let titles = search.titles_error.iter().map(|e| format!("✗ {e}"));
    let errors: Vec<String> = sites.chain(titles).collect();
    if !errors.is_empty() {
        let text = format!("{}\nÉchap puis r : réessayer", errors.join("\n"));
        let text = Paragraph::new(text)
            .style(theme.error())
            .wrap(Wrap { trim: true });
        let room = match search.lines.is_empty() {
            true => rest.height,
            false => rest.height / 2,
        };
        let height = wrapped_height(&text, rest.width).min(room);
        let [top, bottom] =
            Layout::vertical([Constraint::Length(height), Constraint::Min(0)]).areas(rest);
        frame.render_widget(text, top);
        rest = bottom;
    }
    if search.lines.is_empty() {
        if loading {
            let line = Line::from("Recherche en cours…").style(theme.dim());
            return message(frame, rest, line);
        }
        if search.answered {
            let text = "Aucun résultat pour ce titre. Essaie son nom japonais ou anglais, ou seulement le premier mot.";
            return empty::draw(
                frame,
                rest,
                theme,
                &GHOST,
                ("見つからない", "Aucun résultat."),
                text,
                &[],
            );
        }
        if !errors.is_empty() {
            return;
        }
        let text = "Écris un nom : les résultats arrivent pendant que tu tapes.";
        let title = ("検索", "Quel anime ce soir ?");
        return empty::draw(frame, rest, theme, &CAT, title, text, &[]);
    }
    if search.ideas {
        let mut title = theme.section(Icon::Fire, "人気", "Idées du moment");
        title.push(Span::styled("  ou écris le nom d'un anime", theme.dim()));
        rest = titled(frame, rest, Line::from(title));
    }
    let (list, side) = sheet::split(rest, app.tmdb.enabled);
    let line = |i: usize| {
        let found = &search.lines[i];
        let (name, origin) = match (&found.source, &found.title) {
            (Some(anime), title) => {
                let tmdb = if title.is_some() { " + TMDB" } else { "" };
                (&anime.name, format!("{}{tmdb}", anime.site().name()))
            }
            (None, Some(title)) => (&title.name, "TMDB".into()),
            (None, None) => return (Line::default(), None),
        };
        let mut line = vec![Span::raw(name.clone())];
        let year = found.title.as_ref().and_then(|t| t.year.as_deref());
        let year = year.map(|y| format!("{y}  ")).unwrap_or_default();
        line.push(Span::styled(format!("  {year}{origin}"), theme.dim()));
        (Line::from(line), Some(Hit::Row(i)))
    };
    let len = search.lines.len();
    draw_list(frame, list, theme, len, Some(search.selected), line);
    sheet::draw(frame, side, app, theme, 0);
}

pub fn library(frame: &mut Frame, area: Rect, app: &App, theme: &Theme) {
    let mut title = theme.section(Icon::Library, "書庫", "Bibliothèque");
    if app.scanning {
        title.push(Span::styled(format!(" {}", spinner(theme)), theme.second()));
    }
    let rest = titled(frame, area, Line::from(title));
    let lines = app.tree.lines();
    let folders = || {
        let dirs = app.settings.all_dirs();
        let dirs = dirs.iter().map(|dir| format::path(dir));
        format!("Dossiers :\n{}", dirs.collect::<Vec<_>>().join("\n"))
    };
    if lines.is_empty() && app.scanning {
        return;
    }
    if lines.is_empty() {
        let text = format!(
            "Aucune vidéo trouvée.\nTes téléchargements et tes dossiers apparaîtront ici.\n\n{}",
            folders()
        );
        let title = ("空っぽ", "Un fantôme garde la place");
        let actions: &[(&str, &str)] = if app.settings.library_dirs.is_empty() {
            &[
                ("a", "ajouter un dossier de vidéos"),
                ("/", "chercher un anime à télécharger"),
                ("r", "relire les dossiers"),
            ]
        } else {
            &[
                ("a", "ajouter un dossier de vidéos"),
                ("x", "retirer un dossier"),
                ("/", "chercher un anime à télécharger"),
                ("r", "relire les dossiers"),
            ]
        };
        return empty::draw(frame, rest, theme, &GHOST, title, &text, actions);
    }
    let wide = area.width + 2 >= WIDE;
    let (list, side) = sheet::split(rest, wide || app.tmdb.enabled);
    let selected = Some(app.library_selected);
    let line = |i: usize| (tree_line(app, &lines[i], theme), Some(Hit::Row(i)));
    let offset = draw_list(frame, list, theme, lines.len(), selected, line);
    for (y, i) in (list.top()..list.bottom()).zip(offset..lines.len()) {
        if !lines[i].node.is_video() {
            let x = list.x + 2 + Span::raw(&lines[i].guide).width() as u16;
            let mark = Rect::new(x, y, 2, 1).intersection(list);
            theme.clickable(mark, Hit::Fold(i));
        }
    }
    if wide && app.info().is_none() {
        let path = lines.get(app.library_selected);
        let path = path.map(|line| format::path(&line.node.path));
        let text = format!("{}\n\n{}", path.unwrap_or_default(), folders());
        message(frame, side, text);
    }
    sheet::draw(frame, side, app, theme, 0);
}

fn state_mark(state: State, theme: &Theme) -> Span<'static> {
    match state {
        State::New => Span::styled("· ", theme.dim()),
        State::Started => Span::styled("▶ ", theme.warning()),
        State::Seen => Span::styled("✓ ", theme.good()),
    }
}

/// What can be done about an error of the source.
fn remedy(detail: &Detail, width: u16) -> &'static str {
    match detail.source {
        Some(_) if width < 54 => "r : réessayer   b : navigateur",
        Some(_) => "r : réessayer   b : ouvrir la page dans le navigateur",
        None => "r : réessayer",
    }
}

pub fn detail(frame: &mut Frame, area: Rect, app: &App, detail: &Detail, theme: &Theme) {
    let Some(season) = detail.seasons.get(detail.season) else {
        let rest = titled(frame, area, Line::from(detail.title.clone().bold()));
        let failed = matches!(detail.remote, Load::Failed(_));
        let text = match &detail.remote {
            Load::Loading if detail.source.is_none() => {
                format!("{} Recherche sur la source…", spinner(theme))
            }
            Load::Loading => format!("{} Chargement des saisons…", spinner(theme)),
            Load::Failed(error) => format!("✗ {error}\n{}", remedy(detail, area.width)),
            _ if !detail.near.is_empty() => {
                "Pas de correspondance certaine sur la source. m : choisir parmi les résultats proches"
                    .into()
            }
            _ if detail.missing => {
                "Anime introuvable sur la source. m : chercher sous un autre nom".into()
            }
            _ => "Aucune saison trouvée.".into(),
        };
        let mut text = Paragraph::new(text).wrap(Wrap { trim: true });
        if failed {
            text = text.style(theme.error());
        }
        let height = wrapped_height(&text, rest.width).min(rest.height);
        let [top, bottom] =
            Layout::vertical([Constraint::Length(height + 1), Constraint::Min(0)]).areas(rest);
        frame.render_widget(text, top);
        return sheet::draw(frame, bottom, app, theme, 0);
    };
    let (area, side) = sheet::split(area, app.info().is_some());
    sheet::draw(frame, side, app, theme, 0);

    let count = detail.seasons.len();
    let mut line = vec![
        Span::styled("‹ ", theme.accent()),
        Span::styled(season.label.clone(), theme.second().bold()),
        Span::styled(" ›", theme.accent()),
        Span::styled(format!("  {}/{count}", detail.season + 1), theme.dim()),
    ];
    let several = app.offered_langs(detail, season).len() > 1;
    let local = || (season.info.is_none() && several).then(|| app.wanted_lang(detail));
    if let Some(lang) = season.lang.as_deref().or_else(local) {
        line.push(Span::raw("  ·  "));
        line.push(Span::styled(lang.to_uppercase(), theme.third().bold()));
        let others: Vec<_> = app
            .offered_langs(detail, season)
            .iter()
            .filter(|l| *l != lang)
            .map(|l| l.to_uppercase())
            .collect();
        if !others.is_empty() {
            line.push(Span::styled(
                format!(" (l : {})", others.join(", ")),
                theme.dim(),
            ));
        }
    }

    let mut status: Vec<Line> = vec![];
    let mut retry = 0;
    match (&detail.remote, &season.probe, season.current_episodes()) {
        (Load::Loading, ..) => status.push(Line::from(format!(
            "{} Recherche sur la source…",
            spinner(theme)
        ))),
        (Load::Failed(error), ..) | (_, _, Some(Load::Failed(error))) => {
            let text = format!("✗ {error}");
            status.extend(
                text.lines()
                    .map(|line| Line::from(line.to_string()).style(theme.error())),
            );
            retry = 2;
        }
        (_, Load::Loading, _) | (_, _, Some(Load::Loading)) => {
            status.push(Line::from(format!(
                "{} Chargement des épisodes…",
                spinner(theme)
            )));
        }
        (Load::Idle, ..) => status
            .push(Line::from("s : chercher les autres épisodes sur la source").style(theme.dim())),
        _ => {}
    }
    if season.probe == Load::Ready(()) && season.lang.is_none() {
        let wanted = app.wanted_lang(detail).to_uppercase();
        let found: Vec<_> = season.langs.iter().map(|l| l.to_uppercase()).collect();
        let text = format!(
            "{wanted} introuvable pour cette saison. Disponible : {} (l pour choisir)",
            found.join(", ")
        );
        status.push(Line::from(text).style(theme.warning()));
    }
    if season.unverified {
        status.push(Line::from("Autres langues : vérification impossible").style(theme.dim()));
    }

    let status = Paragraph::new(status).wrap(Wrap { trim: true });
    let hint_text = Paragraph::new(remedy(detail, area.width))
        .style(theme.dim())
        .wrap(Wrap { trim: true });
    let rows = app.rows(detail);
    // A long message must not push the episodes out of a small window.
    let seasons_height = if area.height < 12 { 1 } else { 2 };
    let kept = 1 + seasons_height + rows.len().min(3) as u16;
    let room = area.height.saturating_sub(kept);
    let retry = wrapped_height(&hint_text, area.width).min(retry).min(room);
    let status_height = wrapped_height(&status, area.width).min(room - retry);
    let [title, seasons, info, hint, list] = Layout::vertical([
        Constraint::Length(1),
        Constraint::Length(seasons_height),
        Constraint::Length(status_height),
        Constraint::Length(retry),
        Constraint::Min(0),
    ])
    .areas(area);
    frame.render_widget(Line::from(detail.title.clone().bold()), title);
    frame.render_widget(Line::from(line), seasons);
    frame.render_widget(status, info);
    frame.render_widget(hint_text, hint);

    let selected = detail.episode.min(rows.len().saturating_sub(1));
    draw_list(frame, list, theme, rows.len(), Some(selected), |i| {
        let line = episode_line(&rows[i], detail, season.lang.as_deref(), theme);
        (line, Some(Hit::Row(i)))
    });
}

fn episode_line(row: &Row, detail: &Detail, lang: Option<&str>, theme: &Theme) -> Line<'static> {
    let marked = detail.marked.contains(&row.number);
    let mut line = vec![
        Span::styled(if marked { "■ " } else { "  " }, theme.accent()),
        state_mark(row.state, theme),
        Span::raw(match row.remote.and_then(|e| e.label.as_ref()) {
            Some(label) if label.starts_with(|c: char| c.is_ascii_digit()) => {
                format!("Épisode {label:<4}")
            }
            Some(label) => format!("{label:<12}"),
            None => format!("Épisode {:<4}", row.number),
        }),
    ];
    if row.state == State::Started && row.resume > 0.0 {
        line.push(Span::raw(" "));
        line.extend(bar(row.ratio, 6, theme));
        line.push(Span::styled(
            format!(" reprise à {}", format::position(row.resume)),
            theme.warning(),
        ));
    }
    if !row.local.is_empty() {
        let langs: Vec<_> = row.local.iter().map(|e| e.lang.to_uppercase()).collect();
        let same = lang.is_none_or(|lang| row.local.iter().any(|e| e.lang == lang));
        let style = if same { theme.good() } else { theme.dim() };
        line.push(Span::styled(
            format!(
                " {}sur le disque ({})",
                theme.icon(Icon::Disk),
                langs.join(", ")
            ),
            style,
        ));
    }
    if let Some(episode) = row.remote
        && !episode.video.is_playable()
    {
        let text = format!(" {}navigateur seulement (b)", theme.icon(Icon::Web));
        line.push(Span::styled(text, theme.dim()));
    }
    Line::from(line)
}

pub fn downloads(frame: &mut Frame, area: Rect, app: &App, theme: &Theme) {
    if app.downloads_locked {
        return message(
            frame,
            area,
            "Les téléchargements sont gérés par une autre fenêtre d'ani-dl.",
        );
    }
    let list = app.queue.sorted();
    if list.is_empty() {
        let text = format!(
            "Aucun téléchargement pour l'instant.\nOuvre un anime, puis t sur un épisode. Il arrivera dans\n{}",
            format::path(&app.settings.download_dir)
        );
        let title = ("準備完了", "Le coffre est prêt");
        let actions = &[
            ("/", "chercher un anime"),
            (",", "changer de dossier, régler la vitesse"),
        ];
        return empty::draw(frame, area, theme, &CHEST, title, &text, actions);
    }
    let selected = app.download_index();
    let width = usize::from(area.width).saturating_sub(52).clamp(16, 50);
    // Either the title of a section, or the index of a download.
    let mut lines: Vec<Result<usize, [&str; 2]>> = vec![];
    for (i, download) in list.iter().enumerate() {
        let title = match download.status {
            _ if download.is_active() && download.paused => ["停止中", "EN PAUSE"],
            Status::Running => ["進行中", "EN COURS"],
            Status::Queued => ["待機中", "EN ATTENTE"],
            _ => ["履歴", "HISTORIQUE"],
        };
        if lines.iter().rev().find_map(|l| l.err()) != Some(title) {
            lines.push(Err(title));
        }
        lines.push(Ok(i));
    }
    // The line is too short for a cause: give it in full below.
    let cause = match list.get(selected).map(|d| &d.status) {
        Some(Status::Failed(reason)) => format!("✗ {reason}"),
        _ => String::new(),
    };
    let cause = Paragraph::new(cause)
        .style(theme.error())
        .wrap(Wrap { trim: true });
    let height = wrapped_height(&cause, area.width).min(area.height / 3);
    let [top, bottom] =
        Layout::vertical([Constraint::Min(0), Constraint::Length(height)]).areas(area);
    let current = lines.iter().position(|line| *line == Ok(selected));
    // After the marks and the name, before the scroll mark.
    let room = usize::from(area.width).saturating_sub(width + 7);
    draw_list(frame, top, theme, lines.len(), current, |i| {
        match lines[i] {
            Ok(i) => (
                download_line(list[i], width, room, theme),
                Some(Hit::Row(i)),
            ),
            Err([japanese, title]) => {
                let title = theme.section(Icon::Download, japanese, title);
                (Line::from(title), None)
            }
        }
    });
    frame.render_widget(cause, bottom);
}

/// `name` then `end` in at most `width` columns: a long name is cut, never
/// what follows.
fn fit(name: &str, end: &str, width: usize) -> String {
    let columns = |text: &str| Span::raw(text).width();
    let mut text = format!("{name}{end}");
    let mut name = name.to_string();
    while columns(&text) > width && name.pop().is_some() {
        text = format!("{}…{end}", name.trim_end());
    }
    while columns(&text) > width {
        text.pop();
    }
    text
}

/// Title in exactly `width` columns.
fn short_title(download: &Download, width: usize) -> String {
    let title = download.title.as_str();
    let anime = download.dir.parent().and_then(|dir| dir.file_name());
    let (name, episode) = anime
        .and_then(|name| title.strip_prefix(name.to_str()?))
        .map_or((title, ""), |rest| title.split_at(title.len() - rest.len()));
    let text = fit(name, episode, width);
    let padding = width - Span::raw(&text).width();
    text + &" ".repeat(padding)
}

/// `room`: columns after the name.
fn download_line(download: &Download, width: usize, room: usize, theme: &Theme) -> Line<'static> {
    let name = short_title(download, width) + "  ";
    match &download.status {
        Status::Queued | Status::Running if download.paused => {
            let transfer = &download.transfer;
            let mut line = vec![Span::raw(format!("  {name}"))];
            // Unknown since the last launch.
            if let Some(total) = transfer.total.filter(|total| *total > 0) {
                let ratio = (transfer.received as f64 / total as f64).clamp(0.0, 1.0);
                let full = (ratio * BAR_WIDTH as f64) as usize;
                let bar = "━".repeat(full) + &"─".repeat(BAR_WIDTH - full);
                line.push(Span::styled(bar, theme.dim()));
                line.push(Span::raw(format!(" {:>3.0}%  ", (ratio * 100.0).floor())));
            }
            line.push(Span::styled("en pause", theme.warning()));
            Line::from(line)
        }
        Status::Queued if download.held => {
            Line::from(format!("  {name}interrompu (p pour reprendre)"))
        }
        Status::Queued => Line::from(format!("  {name}")),
        Status::Running => {
            let transfer = &download.transfer;
            let mut line = vec![Span::raw(format!("  {name}"))];
            let mut text = match transfer.total.filter(|total| *total > 0) {
                Some(total) => {
                    let ratio = (transfer.received as f64 / total as f64).clamp(0.0, 1.0);
                    line.extend(bar(ratio, BAR_WIDTH, theme));
                    format!(" {:>3.0}%", (ratio * 100.0).floor())
                }
                None if transfer.received > 0 => format::size(transfer.received),
                None => {
                    line.extend(waiting_bar(BAR_WIDTH, room, theme));
                    String::new()
                }
            };
            if let Some(speed) = transfer.speed {
                text += &format!("  {}/s", format::size(speed.max(0.0) as u64));
            }
            if let Some(eta) = transfer.eta {
                text += &format!("  {}", format::duration(eta));
            }
            line.push(Span::raw(text));
            Line::from(line)
        }
        ended => {
            let (mark, style, end) = match ended {
                Status::Done => (
                    "✓ ",
                    theme.good(),
                    download.size.map(format::size).unwrap_or_default(),
                ),
                Status::Failed(reason) => ("✗ ", theme.error(), reason.clone()),
                _ => ("- ", theme.dim(), "annulé".into()),
            };
            let date = download.finished.map(format::date).unwrap_or_default();
            Line::from(vec![
                Span::styled(mark, style),
                Span::raw(name),
                Span::styled(format!("{date:<18} {end}"), theme.dim()),
            ])
        }
    }
}
