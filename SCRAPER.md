# Scraper Architecture

ani-dl uses a modular scraper system to fetch anime data directly from catalog sites, instead of relying on a static JSON file.

## How it works

The scraper follows a simple 3-step pipeline:

```
1. Search     user query  -->  list of matching animes
2. Seasons    anime page  -->  available seasons + languages
3. Episodes   season page -->  playable video URLs
```

Each step returns structured data shown by the interface.

## The `Source` trait

Every catalog site implements the `Source` trait defined in `src/sources/mod.rs`:

- `search(query)` returns anime names and identifiers (`slug`)
- `get_seasons(anime)` returns the seasons, with their identifier, label and announced languages
- `probe_langs(anime, season)` completes the languages of one season; `unverified` tells
  that the source refused to answer, which is not the same as "no such language"
- `get_episodes(anime, season_id, lang)` returns numbered episodes with their page

Sources run in background threads (`src/runtime.rs`), so they may block but must
not print anything. A refused request must be returned as an error: it is shown
to the user, never worked around.

## anime-sama

Implementation: `src/sources/anime_sama.rs`

### Pipeline details

| Step | Method | How |
|------|--------|-----|
| Search | `POST /template-php/defaut/fetch.php` | Form body `query=...`, returns HTML fragments with `a.asn-search-result` links |
| Seasons | `GET /catalogue/{slug}/` | Parse `panneauAnime("label", "path/lang")` JS calls, except the commented ones |
| Languages, episodes | `GET /catalogue/{slug}/{path}/{lang}/` | Read the variables below in the page |
| Address of a player | `GET /api/lien.php?j={token}&l={id}` | Asked when the episode is played or downloaded, with a fresh token. Answers `{"u": "https://..."}` or `{"erreur": "..."}` |

### Page of a season

| Variable | Content |
|----------|---------|
| `languesDispo` | Every language of the season |
| `eps1`, `eps2`... | One array per video host, one position per episode: an address, or `lien:{id}` |
| `epsMeta` | Host of each `lien:{id}`, then a mark if the video is deleted |
| `epsJeton` | Token for `lien.php`. It expires: never keep it |
| `lecteursInfos` | Hosts; those with `mort` no longer work |
| `liensHS` | Broken addresses |
| `epsOrdreFinal` | When missing, the first two arrays are swapped |

Mirrors with an older version of the site have none of this. The arrays are then
read in `episodes.js`, next to the page, and the languages are found with a HEAD
request for each. The main site answers 403 to these requests.

## voiranime

Implementation: `src/sources/voir_anime.rs`. Slugs start with `voiranime:`, which
tells the two sites apart everywhere (progress, folders, TMDB choices).

| Step | Method | How |
|------|--------|-----|
| Search | `POST /wp-admin/admin-ajax.php` | `action=wp-manga-search-manga&title=...`, returns JSON; only the `video` type is kept |
| Seasons | none | One entry per season and per language: always a single season |
| Episodes | `GET /anime/{slug}/` | `li.wp-manga-chapter > a`, latest first |
| Players | `GET` the page of the episode, when playing | JSON of `thisChapterSources` |

Episodes without a number ("OAV", "12.5") are numbered from 9001, so that new
episodes never change their number.

## Video hosts

Implementation: `src/hosts.rs`. Every player of an episode is checked at once, and
the highest picture wins. The search ends at the first 1080p, or 8 seconds after
it started if one player works.

| Hosts | How |
|-------|-----|
| sibnet, mail.ru, vk, ok.ru, dailymotion... | Left to yt-dlp |
| sendvid, vidmoly, uqload, voembed... | Address read in the page of the player |
| streamtape | Address put together from the page |
| others | Same as above, then yt-dlp. An episode with only such hosts is offered in the browser on anime-sama |

To support another host, edit the lists at the top of the file.

## Domain resolution & mirrors

anime-sama rotates its domain regularly (`.to`, `.xyz`, `.org`, `.fr`, ...), so
the base URL is **not** hardcoded. It is resolved at the first request by `src/config.rs`,
in order of precedence:

1. **`ANIME_SAMA_BASE_URL`** — explicit override, used as-is, no probing.
   Handy for testing/CI or forcing a brand-new domain on the spot.
2. **`ANIME_SAMA_MIRRORS`** (comma/newline separated) **or** the user config
   file `~/.config/ani-dl/mirrors.txt` — every entry is probed with a search request; the
   first one that answers it without an error or a redirect wins (a "we moved"
   page is not a working mirror).
3. **Built-in default list** — used when there is no env var / config file, or
   when every mirror of the config file fails.

`mirrors.txt` is auto-created (self-documented) on first run, so when a domain
moves you just edit a text file — no recompile needed.

```
# ~/.config/ani-dl/mirrors.txt — one domain per line, first reachable wins
https://anime-sama.to
https://anime-sama.xyz
```

`AnimeSama::new(base_url)` receives the resolved URL; all requests are built
from `self.base_url`.

## Adding a new source

To add support for a new catalog site:

1. Create `src/sources/your_site.rs`
2. Implement the `Source` trait
3. Register the module in `src/sources/mod.rs`: `pub mod your_site;`
4. Create it in `connect` (`src/runtime.rs`)
5. Add its video hosts to `SUPPORTED_HOSTS` if yt-dlp can read them

The key constraint: `get_episodes` must return URLs that yt-dlp can resolve into playable streams. Test with `yt-dlp --simulate <url>` before integrating.
