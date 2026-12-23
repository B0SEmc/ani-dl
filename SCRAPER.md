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

## Current source: anime-sama

Implementation: `src/sources/anime_sama.rs`

### Pipeline details

| Step | Method | How |
|------|--------|-----|
| Search | `POST /template-php/defaut/fetch.php` | Form body `query=...`, returns HTML fragments with `a.asn-search-result` links |
| Seasons | `GET /catalogue/{slug}/` | Parse `panneauAnime("label", "path/lang")` JS calls; HEAD probe of the opened season for additional languages (VF, VA) |
| Episodes | `GET /catalogue/{slug}/{path}/{lang}/episodes.js` | Parse `var epsN = [...]` arrays, pick best supported host |

### Multi-source video hosts

The `episodes.js` file contains multiple arrays (`eps1`, `eps2`, `eps3`...), each pointing to a different video host. The scraper picks the best one based on yt-dlp compatibility:

| Priority | Host | Status |
|----------|------|--------|
| 1 | sibnet.ru | Supported by yt-dlp |
| 2 | sendvid.com | Supported by yt-dlp |
| - | others (vidmoly, embed4me...) | Offered in the browser only |

To update this list, edit `SUPPORTED_HOSTS` in `src/sources/mod.rs`.

### Language detection

The anime pages (`panneauAnime()` calls) only list VOSTFR paths. VF and VA versions exist but aren't listed in the HTML. The scraper probes for them with HEAD requests on `episodes.js` for each season path.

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
