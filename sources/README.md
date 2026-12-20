# Lumen manga sources

A source tells Lumen where a manga site keeps three things: its **lists** (popular, latest, search),
a manga's **chapter list**, and the **pictures** of a chapter. It is a JSON file of rules. Lumen reads
the site's pages (HTML or JSON) with those rules. A source is only data, so installing one can't run
anything on your PC.

Most people never write one. In **Read → Manga & comics → Browse → Add a site**, paste a site's
address and Lumen recognises the common layouts (Madara, MangaThemesia) by itself. Write rules only
for a site Lumen doesn't recognise. Start from an existing source (⋯ → "Save its rules").

## A whole source

```json
{
  "lumen": 1,
  "id": "my-site",
  "name": "My Site",
  "lang": "en",
  "version": 1,
  "base": "https://example.com",
  "reading": "rtl",
  "nsfw": false,
  "headers": { "Cookie": "adult=1" },
  "image_headers": { "Referer": "{base}/" },
  "rate_ms": 300,

  "popular": { "url": "{base}/manga?page={page}", "list": "div.item", "item": { "title": "h3", "url": "a@href", "cover": "img@img" }, "next": "a.next" },
  "latest":  { "url": "{base}/latest?page={page}", "list": "div.item", "item": { "title": "h3", "url": "a@href", "cover": "img@img" }, "next": "a.next" },
  "search":  { "url": "{base}/search?q={q}&page={page}", "list": "div.item", "item": { "title": "h3", "url": "a@href", "cover": "img@img" } },

  "manga": { "title": "h1", "author": ".author a", "artist": ".artist a", "description": ".summary", "genres": ".genres a", "status": ".status", "cover": ".cover img@img" },

  "chapters": { "list": "ul.chapters li", "item": { "name": "a", "url": "a@href", "date": ".date", "scanlator": ".group" } },

  "pages": { "list": "div.reader img", "image": "@img" }
}
```

- `base` is the site's address. Relative links are resolved against the page they're on.
- `reading` suggests a reading mode: `rtl`, `ltr` or `webtoon`.
- `headers` go with every request; `image_headers` go with picture requests (most sites want a `Referer`).
- `rate_ms` is the pause between requests to the site (default 250).

## Requests

Every list, `manga`, `chapters` and `pages` rule can say how to fetch its page:

| key | meaning |
|---|---|
| `url` | a template, or a list of templates (one per page number) |
| `method` | `GET` (default) or `POST` |
| `form` | form fields for a POST, e.g. `{ "action": "get_chapters", "id": "{mid}" }` |
| `body` | a raw body (JSON bodies get `Content-Type: application/json`) |
| `headers` | extra headers for this request |
| `type` | `html`, `json` or `text` (default: guessed) |
| `extract` | a field run on the raw answer first, e.g. `"$.html"` when JSON wraps HTML |

`manga`, `chapters` and `pages` fetch `{url}` (the manga or chapter address) when no `url` is given.

Template words: `{base}` `{host}` `{url}` `{url_slash}` `{path}` `{q}` (search words, URL-encoded)
`{qraw}` `{page}` `{page0}` (page − 1) `{offset}` `{per_page}` `{wppage}` (`page/2/` on page 2 and up, WordPress style)
`{weekday}` `{year}` `{lang}`, plus your own:

- `"vars"` at the top level: fixed values, e.g. `{ "dir": "comics" }`, used as `{dir}`.
- `"vars"` inside a rule: fields read from the address, e.g. `{ "id": ["regex:title/(\\d+)"] }`.
- `"page_vars"` inside a `chapters` rule: fields read from the manga's own page first (for example a post id that an AJAX request needs).

## Fields

A field finds text on the page:

| form | example | means |
|---|---|---|
| `selector` | `"h1.title"` | the text of the first match |
| `selector@attr` | `"a@href"` | an attribute |
| `selector@img` | `"img@img"` | the real picture address (handles `data-src`, `data-lazy-src`, `srcset`…) |
| `@attr` | `"@href"` | an attribute of the element itself |
| `selector@own` / `@html` | `"h1@own"` | only the element's own text / its inner HTML |
| `$.path` | `"$.data[*].attributes.title.en"` | a JSON path |
| `=text` | `"=Ongoing"` | a fixed value (with `{vars}`) |
| `[steps…]` | `["css:script", "regex:images = (\\[.*?\\])", "json:$[*]"]` | a pipeline |
| `{"any": [f1, f2]}` | | the first field that finds something |
| `{"all": [f1, f2]}` | | everything both find |

Pipeline steps: `css:SEL` `attr:NAME` `img` `text` `own` `html` `outer` `json:PATH` `regex:PATTERN` (group 1 of every match)
`match:PATTERN` `nomatch:PATTERN` `replace:PATTERN=>WITH` `trim` `abs` `first` `last` `index:N` `slice:A,B` `reverse`
`unique` `split:SEP` `join:SEP` `prefix:X` `suffix:X` `default:X` `const:TEMPLATE` `tpl:TEMPLATE` `num` `date` `date:FORMAT`
`status` `b64` `urldecode` `unescape` `lower` `upper` `count` `next` (the element after) `parent`.

`tpl:` builds a string from the current JSON value: `"tpl:https://img.example.com/{$.id}/{$.cover.file}.jpg"`
(`{.}` is the value itself).

JSON paths: `$.a.b`, `[0]`, `[-1]`, `[*]`, `.*`, `..name`, `['key']`, `[?type=cover]`, `[?type!=x]`, `[?key]`, `[1:3]`.

## Lists, chapters and pages

- Lists: `list` finds one element per manga; `item` has `title`, `url`, `cover`. `next` is a field that finds
  something when there's another page. Without it, `per_page` says a full page means "maybe more".
- `chapters`: `list` + `item` (`name`, `url`, `number`, `date`, `scanlator`). `next` is a field giving the next
  page's address (Lumen follows it), or use `per_page` with `{page}`/`{offset}` in `url` for numbered pages.
  `order: "asc"` when the site lists the oldest chapter first (default: newest first). `numbers: "index"`
  numbers chapters 1, 2, 3… instead of reading numbers from their names. `date_format` (chrono, e.g. `%d/%m/%Y`)
  when dates are unusual (dates like "2 hours ago", "Jan 5, 2024", ISO and timestamps work without it).
- `pages`: `images` (a field giving every picture address) or `list` + `image`. `next` follows chapters split
  over several pages.
- `chapters` and `pages` can be a **list of rules**: Lumen tries them in order until one finds something
  (see `templates/madara.json`, which tries the page, then two kinds of AJAX request).

## Templates

`{ "template": "madara", "base": "https://…", "name": "…", "vars": { "dir": "manga" } }` is a whole source: the
template's rules plus your address. Anything you add overrides the template. Templates: `madara`, `mangathemesia`, `foolslide`, `mmrcms`.

## Source lists

A source list is a JSON file you can share:

```json
{ "name": "My sources", "sources": [ { "id": "my-site", "name": "My Site", "lang": "en", "version": 2, "url": "my-site.json" } ] }
```

`url` is relative to the list (or a full address). A list entry can also hold the whole source inline.
Lumen shows **Update** when an entry's `version` is higher than the installed one.
