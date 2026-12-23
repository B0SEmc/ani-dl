## Table of Contents

- [Install](#install)
  - [From Repos](#installation)
  - [From Source](#build)
- [Dependencies](#dependencies)
- [Usage](#usage)
- [Settings](#settings)
- [Descriptions, posters and trends (TMDB)](#descriptions-posters-and-trends-tmdb)
- [How it works](#how-it-works)
- [Configuration — mirrors](#configuration--mirrors)
- [Versions](#versions)
- [Disclaimer](./disclaimer.md)
- [Thanks](#thanks)

## Demo

[![asciicast](https://github.com/B0SEmc/ani-dl/raw/master/demo.svg)](https://asciinema.org/a/tk9KzxVeL42SZaKQ32i3oQQ58)

## Dependencies

[yt-dlp](https://github.com/yt-dlp/yt-dlp)
[mpv](https://mpv.io/)

## Installation

<details>
  <summary>Arch Linux (AUR)</summary>
  
  ```bash
  yay -S ani-dl
  ```
</details>
<details>
  <summary>Scoop (Windows)</summary>
  
  ```bash
  scoop bucket add extras
  scoop bucket add sendus https://github.com/S3nda/Sendus
  scoop install ani-dl
  ```
</details>
<details>
  <summary>Cargo</summary>
  
  ```bash
  cargo install ani-dl
  ```
</details>

## Build
```bash
git clone https://github.com/B0SEmc/ani-dl.git
cd ani-dl
cargo build --release
```
## Usage

```bash
ani-dl               # open the app
ani-dl fire force    # search for an anime
ani-dl continue      # resume the last episode you started
ani-dl -- continue   # search for the word "continue"
ani-dl doctor        # check mpv, yt-dlp, the sites, your settings and the display
```

Four tabs, reached with `1`-`4` or `Tab`: home, search, library and downloads.
Press `?` in the app for every key. The mouse works too: click to select, click
again to open, wheel to scroll. Hold `Shift` (`Option` in iTerm2) to select text.

| Key | Action |
|---|---|
| `/` | search |
| `Enter` | open, or play (local file first, then streaming) |
| `t` | download the episode, or the selection (`Space`, `a` for all) |
| `l` | change language |
| `v` | seen / not seen |
| `D` | move the video to the trash, after a confirmation |
| `p` | in the downloads tab: pause a download, or resume it where it was |
| `i` | read the whole description, useful in a small window |
| `b` | open the episode, or the page the source refuses to the app, in the browser |
| `m` | fix a wrong or missing description |
| `,` | settings |
| `A` | about: version, project, sources |
| `K` | set the TMDB key |
| `J` | journal: every message since the start, complete and with its time (`x` removes one, `X` all) |

Playback resumes where you stopped. Downloads continue in the background while
you browse; interrupted ones are offered again at the next launch.

## Settings

Press `,` in the app: every change is applied and saved at once. They are kept in
`~/.config/ani-dl/config.toml` (`%APPDATA%\ani-dl` on Windows), created on first
launch, which you can also edit by hand:

```toml
download_dir = "/Users/me/Movies/ani-dl"
library_dirs = ["/Volumes/Disk/Anime"]  # extra folders shown in the library
language = "vostfr"                     # or "vf"
parallel_downloads = 3                  # 1 to 6
country = "FR"                          # for "Où regarder"
images = "auto"                         # "blocs" for colored blocks, "non" for none
icons = "auto"                          # "nerd" or "simple"
animations = true
mouse = true                            # false: the terminal keeps the mouse
```

The icons need a [Nerd Font](https://www.nerdfonts.com). If you see squares,
press `?` then `i`. Nothing moves, and nothing is redrawn, when you have not
touched the app for 20 seconds or when its window is in the background.
Set `NO_COLOR=1` to remove the colors.

Videos are stored as `Name/S1/Name S1E02.mp4`, with ` VF` added for that
language. Versions before the app interface wrote to the current folder: add
that folder with `a` in the library tab.

The library shows your folders as a tree: `→` opens a folder, `←` closes it or goes
up, `Enter` plays a video or opens the page of an anime. `a` browses the disk to add
a folder: `Enter` goes in, then chooses it, `n` creates one, and `/` types a path.

## Descriptions, posters and trends (TMDB)

Optional: without a key, everything else works the same.

1. Create a free account on [themoviedb.org](https://www.themoviedb.org), then
   ask for a key in Settings → API.
2. Copy the **API Read Access Token** (the long one, not the short API key).
3. Press `K` in ani-dl and paste it. It is checked, then stored in
   `~/.config/ani-dl/tmdb_token`, readable by you only. The `TMDB_TOKEN`
   environment variable takes precedence.

An anime of the source gets a description only when there is no doubt about it.
Press `m` on its page to choose another one; the choice is remembered.

Posters are real images in Ghostty, kitty, iTerm2, WezTerm and terminals with
Sixel, and colored blocks elsewhere. They are cached (200 MB at most).

This product uses the TMDB API but is not endorsed or certified by TMDB.
Streaming offers come from [JustWatch](https://www.justwatch.com).

## How it works

ani-dl searches [voiranime](https://voiranime.cx) and anime-sama live: there is
no catalogue to download or keep up to date. Both are asked at the same time, and
results appear as soon as one of them answers, voiranime first. When a site is
down or refuses the app, the other one keeps working.

- anime-sama has one page per anime, with its seasons and languages.
- voiranime has one entry per season and per language: "(VF)" is in the name.
  Your folders and your progress are kept separately for each site.

When you play or download an episode, every player offered by the site is
checked, and the best quality wins. The search stops at the first 1080p.

The scrapers live in `src/sources/` (one file per site) and `src/hosts.rs`
(video hosts).

## Configuration — mirrors

If voiranime moves to a domain ani-dl does not know, give it the new one:

```bash
VOIRANIME_URL=https://voiranime.new-domain ani-dl
```

anime-sama changes domain from time to time (`.to`, `.xyz`, `.org`, `.fr`...).
ani-dl looks for a live domain at the first search, so it keeps working across rotations.

- On first run it creates `~/.config/ani-dl/mirrors.txt` (one domain per line,
  first one whose catalogue answers wins). When the domain moves, just edit this
  file — no rebuild. Built-in mirrors are tried if none of yours works, and
  `ani-dl doctor` lists the skipped ones.
- Force a specific domain for one run:
  ```bash
  ANIME_SAMA_BASE_URL=https://anime-sama.xyz ani-dl
  ```
- Override the whole probe list inline:
  ```bash
  ANIME_SAMA_MIRRORS="https://anime-sama.xyz,https://anime-sama.to" ani-dl
  ```

## Versions

ani-dl follows [Semantic Versioning](https://semver.org). The version is shown
at the bottom right of the app and by `ani-dl --version`, and
[CHANGELOG.md](./CHANGELOG.md) says what each one changes.

To release a version:

1. In `CHANGELOG.md`, rename "Unreleased" to the new version and its date.
2. Put the same number in `Cargo.toml`. `cargo test` fails if they differ.
3. Commit, tag it `vX.Y.Z`, and create the GitHub release from that tag: the
   programs are built automatically.

## Thanks

- [ani-cli](https://github.com/pystardust/ani-cli) for the inspiration and their disclaimer
- [@S3nda](https://github.com/S3nda) for making the original scraper
- [@Tetardtek](https://github.com/Tetardtek) for the first live anime-sama scraper (#28)
