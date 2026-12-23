//! The library as a tree of folders, opened and closed in place.

use crate::library::{Library, LocalEpisode};
use crate::naming::{folder_number, normalize_title};
use std::collections::HashSet;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq)]
pub enum Kind {
    Folder,
    /// Name of the anime in the library.
    Anime(String),
    Season,
    /// Number and language, when the name of the file gives them.
    Video(Option<(u32, String)>),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Node {
    pub name: String,
    pub path: PathBuf,
    pub kind: Kind,
    pub children: Vec<Node>,
    /// Videos inside, at any depth.
    pub videos: usize,
}

/// One visible line of the tree.
#[derive(Debug, Clone)]
pub struct Branch<'a> {
    pub node: &'a Node,
    /// `│ ├ `, before the name.
    pub guide: String,
    pub open: bool,
    /// Anime and season folder this line belongs to.
    pub anime: Option<&'a str>,
    pub season: Option<&'a str>,
    /// Line of the folder around it.
    pub parent: Option<usize>,
}

#[derive(Debug, Default)]
pub struct Tree {
    /// The folders of the library, or nothing without any video.
    roots: Vec<Node>,
    /// Folders that are not as they first appear: the roots are open, the others
    /// closed.
    toggled: HashSet<PathBuf>,
}

impl Node {
    fn new(name: String, path: PathBuf) -> Self {
        Self {
            name,
            path,
            kind: Kind::Folder,
            children: vec![],
            videos: 0,
        }
    }

    pub fn is_video(&self) -> bool {
        matches!(self.kind, Kind::Video(_))
    }

    /// Add a video, and the folders leading to it. An episode is always in
    /// `anime/season/file`.
    fn add(&mut self, path: &Path, episode: Option<(&str, &LocalEpisode)>) {
        let Ok(relative) = path.strip_prefix(&self.path) else {
            return;
        };
        let mut node = self;
        for (depth, part) in relative.iter().enumerate() {
            node.videos += 1;
            // The videos of a folder follow each other: look at the end first.
            let known = |child: &Node| child.path.file_name() == Some(part);
            let index = node.children.iter().rposition(known).unwrap_or_else(|| {
                let name = part.to_string_lossy().into_owned();
                let child = Node::new(name, node.path.join(part));
                node.children.push(child);
                node.children.len() - 1
            });
            node = &mut node.children[index];
            match (episode, depth) {
                (Some((anime, _)), 0) => node.kind = Kind::Anime(anime.into()),
                (Some(_), 1) => node.kind = Kind::Season,
                _ => {}
            }
        }
        node.kind = Kind::Video(episode.map(|(_, e)| (e.number, e.lang.clone())));
        node.videos = 1;
    }

    /// Folders first, then the videos: S2 before S10, by name for the others.
    fn sort(&mut self) {
        self.children.sort_by_cached_key(|child| {
            let number = match &child.kind {
                Kind::Season => folder_number(&child.name),
                Kind::Video(episode) => episode.as_ref().map(|(number, _)| *number),
                _ => None,
            };
            (
                child.is_video(),
                number.unwrap_or(u32::MAX),
                normalize_title(&child.name),
                child.name.clone(),
            )
        });
        self.children.iter_mut().for_each(Node::sort);
    }
}

impl Tree {
    /// Show these videos. What was open stays open.
    pub fn fill(&mut self, library: &Library, dirs: &[PathBuf]) {
        let folder = |path: &Path| Node::new(path.display().to_string(), path.into());
        let mut roots: Vec<Node> = dirs.iter().map(|dir| folder(dir)).collect();
        let mut add = |root: &Path, path: &Path, episode: Option<(&str, &LocalEpisode)>| {
            let index = roots.iter().position(|node| node.path == root);
            let index = index.unwrap_or_else(|| {
                roots.push(folder(root));
                roots.len() - 1
            });
            roots[index].add(path, episode);
        };
        for anime in &library.animes {
            for episode in anime.seasons.iter().flat_map(|season| &season.episodes) {
                if let Some(root) = episode.path.ancestors().nth(3) {
                    add(root, &episode.path, Some((&anime.name, episode)));
                }
            }
        }
        for path in &library.loose {
            let around = dirs.iter().filter(|dir| path.starts_with(dir));
            let closest = around.max_by_key(|dir| dir.iter().count());
            if let Some(root) = closest.map(PathBuf::as_path).or(path.parent()) {
                add(root, path, None);
            }
        }
        // An empty folder was still added by the user, who looks for it.
        if roots.iter().all(|root| root.videos == 0) {
            roots.clear();
        }
        roots.iter_mut().for_each(Node::sort);
        self.roots = roots;
    }

    /// Visible lines. A single root is not shown: it would only be in the way.
    pub fn lines(&self) -> Vec<Branch<'_>> {
        let mut lines = vec![];
        let first = match &self.roots[..] {
            [only] => &only.children,
            several => several,
        };
        self.walk(first, None, &mut lines);
        lines
    }

    /// Add these nodes, inside the last line if there is a guide.
    fn walk<'a>(&'a self, nodes: &'a [Node], above: Option<&str>, lines: &mut Vec<Branch<'a>>) {
        let parent = above.map(|_| lines.len() - 1);
        let (anime, season) = parent.map_or((None, None), |i| (lines[i].anime, lines[i].season));
        for (i, node) in nodes.iter().enumerate() {
            let last = i + 1 == nodes.len();
            let guide = |end: &str| above.map(|above| format!("{above}{end}"));
            let open = self.is_open(node);
            lines.push(Branch {
                node,
                guide: guide(if last { "└ " } else { "├ " }).unwrap_or_default(),
                open,
                anime: match &node.kind {
                    Kind::Anime(name) => Some(name),
                    _ => anime,
                },
                season: match &node.kind {
                    Kind::Season => Some(&node.name),
                    _ => season,
                },
                parent,
            });
            if open {
                let inside = guide(if last { "  " } else { "│ " }).unwrap_or_default();
                self.walk(&node.children, Some(&inside), lines);
            }
        }
    }

    fn is_open(&self, node: &Node) -> bool {
        let root = self.roots.iter().any(|root| root.path == node.path);
        !node.is_video() && root != self.toggled.contains(&node.path)
    }

    /// Open or close the folder of a line. A folder opens with the only folder
    /// it has.
    pub fn toggle(&mut self, line: usize) {
        let lines = self.lines();
        let Some(Branch { mut node, open, .. }) = lines.get(line).cloned() else {
            return;
        };
        let mut paths = vec![];
        while !node.is_video() && self.is_open(node) == open {
            paths.push(node.path.clone());
            match &node.children[..] {
                [only] if !open => node = only,
                _ => break,
            }
        }
        for path in paths {
            if !self.toggled.remove(&path) {
                self.toggled.insert(path);
            }
        }
    }
}
