# Changelog

This project follows [Semantic Versioning](https://semver.org):

- **MAJOR** (`x.0.0`): something you rely on changes or disappears, such as a
  command, a setting, or where and how the videos are stored.
- **MINOR** (`0.x.0`): something new, and everything else still works the same.
- **PATCH** (`0.0.x`): only fixes.

## [Unreleased]

## [2.0.0] - 2026-12-23

### Changed

- **Breaking:** `ani-dl` now opens a full-screen app instead of asking questions
  one after the other.
- **Breaking:** videos go to one folder (`~/Movies/ani-dl` on macOS, see
  `download_dir`) instead of the folder `ani-dl` was started from. Nothing is
  moved: add your old folders to the library.
- **Breaking:** files are named `Name/S1/Name S1E02.mp4`, with ` VF` added for
  that language.

### Added

- voiranime, next to anime-sama. Both are searched at the same time, and each
  result tells where it comes from. One can fail without stopping the other.
- Messages appear in a frame in the corner, then leave by themselves. `J` opens the
  journal, which keeps them complete, with their time, until you remove them.
- Results named in Japanese ("Sousou no Frieren") and later seasons ("Overlord II",
  "Overlord 4") get the TMDB information of their series.
- The best quality is chosen among all the players of an episode. Streamtape,
  Vidmoly and Uqload are now supported.
- Home, search, library and downloads tabs, usable with the keyboard or the mouse.
- Playback resumes where it stopped: "Reprendre" on the home tab, `ani-dl continue`.
- `ani-dl <title>` searches at once; `ani-dl doctor` checks the installation.
- Downloads in the background, with their history, and an animation while they get
  ready. Each one can be paused and resumed (`p`). Interrupted ones are offered
  again.
- Descriptions, posters, trends and "Où regarder" from TMDB, with an optional key.
- Settings window (`,`): every change is applied and saved at once.
- About window (`A`), and the version at the bottom right of the screen.
- The library is a tree of folders, opened in place with the arrows.
- Folders are added to the library by browsing the disk, where one can also be
  created, and removed from it.
- Nerd Font icons, colors and light animations, which can all be turned off.

### Fixed

- anime-sama works again: its episodes are read in the page of the season, since
  the site now refuses the file used before (error 403).
- Seasons, languages and missing episodes of anime-sama are read correctly.
- A source that refuses to answer is reported as such, not as "no results".

## 1.6.0 - 2026-02-22

Last version without a changelog. See the
[commits](https://github.com/B0SEmc/ani-dl/commits/master).
