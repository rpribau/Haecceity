# Haecceity-Fetch and HaecceityBot

This is the text of Haecceity's bot page: the address in every request's user agent (`+https://rpribau.github.io/haecceity-bot/`) must show it before
a release. It tells a site's operator who is fetching, from where, what we honour and how to
block us.

## Who we are

Haecceity is an open-source agent harness: a program a person runs on their own computer to work with an AI model of
their choice. It has its own web engine. It sends two user agents:

| User agent | Sent when |
|---|---|
| `Haecceity-Fetch/<version> (+https://rpribau.github.io/haecceity-bot/)` | A person's session asked for it: their agent searched or read a page for a question they asked, or they ran `/web` or `hae web` themselves |
| `HaecceityBot/<version> (+https://rpribau.github.io/haecceity-bot/)` | The opt-in crawler, which a person starts on their own machine (off by default), and `hae-search`, a self-hosted index server run by its operator. A server's operator publishes their own contact (it is in the server's `/v1/stats`); the user agent stays `HaecceityBot/<version> (+https://rpribau.github.io/haecceity-bot/)` |

No other header identifies us, no request is ever retried under another user agent, and neither token pretends to be
a browser.

## Where requests come from

- **`Haecceity-Fetch` comes from each user's own machine and IP address**: a laptop at home, an office, a café, a
  phone's network. There is no Haecceity service in between and no list of addresses to publish, so there is **no IP
  list and no reverse-DNS verification** for `Haecceity-Fetch`. The user agent is the declaration.
- **`HaecceityBot` crawls** either from a person's own machine (the opt-in crawler, which only follows pages that
  person's sessions read, their links two levels deep and their hosts' sitemaps) or from the server of whoever runs a
  `hae-search` instance (that operator, not the Haecceity project, runs it).
- Nobody receives the pages but the person who asked (and, for a `hae-search` server, its operator). Haecceity's
  authors receive nothing: no telemetry, no shared index.

## What we honour

| Rule | How |
|---|---|
| `robots.txt` | [RFC 9309](https://www.rfc-editor.org/rfc/rfc9309): groups by `User-agent`, our token matched case-insensitively **as a whole token** (a group for `Fetch` does not match `Haecceity-Fetch`: write our token), longest match wins, a tie allows. A 4xx `robots.txt` allows all; a 5xx or no answer disallows all until it can be read (a copy up to 30 days old is used meanwhile); cached at most 24 h. Every page, sitemap, feed, discovery and crawl request obeys it, through redirects too. A disallowed page is never fetched another way (not from an archive or a cache either) |
| Registry APIs | Six sources whose operators document their APIs for programs (Wikipedia, Wiktionary, Wikinews, Wikidata, arXiv, PyPI) are called as API clients under those operators' terms (Wikimedia's API etiquette: requests in series, one connection, a descriptive user agent with a contact, `Retry-After` obeyed; arXiv: one request per 3 s, one connection, e-prints never stored or served; PyPI's JSON API). **A `robots.txt` group naming `Haecceity-Fetch` or `HaecceityBot` is obeyed for those APIs too.** Only a person's own query calls them; the crawler and `hae-search` never do |
| `Crawl-delay` | Honoured in full by both tokens, whatever its value. The crawler skips a host that asks more than 60 s |
| Content Signals | `ai-input=no`: the page is never shown to a model. `search=no`: never kept in an index, never crawled. (`ai-train` does not apply: Haecceity never trains a model) |
| Page signals | `X-Robots-Tag` and `<meta name="robots">`, `<meta name="haecceity-fetch">`, `<meta name="haecceitybot">`: `noindex` (not kept), `nosnippet` (title and URL only), `noai` (treated as `ai-input=no`) |
| Bot protection | A challenge page, a CAPTCHA, a 403 or a 418 is never solved and never retried: the host is left alone for an hour for that token and the person is told to open the page in a browser |

## Rates

| Who | Per host |
|---|---|
| `Haecceity-Fetch` | At most 1 request per second sustained, a burst of 2, 2 at once; a search reads at most 8 pages and makes at most 40 requests in all |
| `HaecceityBot` | 1 request per 2 s, one at a time; at most 200 requests per host and 2,000 in all per day from one crawler |
| Both | One interval per host shared by every session and the crawler on a machine. `429`: at most one retry, after `Retry-After` (capped at 300 s) when it fits; without `Retry-After`, none, and a 60 s pause. Three failures in a row: the host is left alone for 15 minutes |

Responses are cached for 15 minutes and then revalidated with `If-None-Match`/`If-Modified-Since`; `no-store` is never
kept. We send no cookies, no `Referer`, no `Authorization` (except a user's own API key to that API's own host), and
only `GET` for pages.

## How to block us

```
# Everything Haecceity does for a person:
User-agent: Haecceity-Fetch
Disallow: /

# The crawlers only (people's own questions still read pages):
User-agent: HaecceityBot
Disallow: /
```

Or allow us and keep pages out of AI input with a Content Signal in the group (`Content-Signal: ai-input=no`), or out
of indexes (`search=no`). Changes apply within 24 hours (our longest `robots.txt` cache).

## Contact

Site operators reach the project by opening an issue at https://github.com/rpribau/haecceity-bot/issues . The operator of a `hae-search`
server is responsible for that server's crawling and answers for it; they publish their own contact.
