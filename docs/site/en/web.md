# Web search and pages

Ask a question that needs it, and the agent searches. In manual mode it asks first and names the sites it will contact.

Haecceity has its own search. It uses no search company. It asks public sites directly, such as documentation, package lists, Stack Exchange, GitHub, Wikipedia, papers, security notices and news feeds, and reads the best pages. This part is an alpha.

## Search yourself

```text
/web search python csv quoting
/web fetch https://docs.python.org/3/library/csv.html
```

In a shell, `hae web search` and `hae web fetch` do the same without a model.

## What it is good at

It is good at documentation, packages, standards, papers and known errors. It is weak at general news, products and small sites it does not know, because it has no index of the whole web. A search takes several seconds. These are expectations. Nobody has measured them.

## What leaves your computer

- **Your question** goes to at most six sites, which the result lists. It holds what the model wrote, not your chat. A question that seems to hold a key, a token or an e-mail address is refused.
- **The address of a page** goes to that site.
- **Your IP address** is seen by every site, as with a browser.

The sites see that it is Haecceity. It never pretends to be a browser.

`/web log` lists every request of this run, and `hae web log` those before.

## Limit it

In **Settings › Web**:

| Setting | What it does |
|---|---|
| **Search the web and read pages** | Turns the web off or on |
| **Only these sites** | Nothing else is read |
| **Never these sites** | These are not read |
| **Remember the pages it read** | Keeps a copy of pages on this computer, to find them again |

Under **More** are the longest wait for a page, the space for remembered pages, the background reader, a search server of your own and the list of web requests.

A change applies when Haecceity starts again. `/web off` turns the web off at once, for this chat.

`/web index clear` deletes the pages it kept.

## When it cannot read a page

| It says | Why |
|---|---|
| `blocked by robots.txt` | The site asks programs not to read that page. Haecceity obeys. Open it in a browser and paste what you need. |
| `blocked by the site's bot protection` | The site showed a test for humans. Haecceity does not try to pass it. |
| `this page needs JavaScript` | Haecceity does not run the scripts of pages. A [browser server](mcp.md#add-one-from-a-shell) can. |
| `is a private or local address` | It does not read addresses of your own network. |
| `today's API quota is used up` | Stack Exchange allows 300 questions a day per connection. It starts again at 00:00 UTC. |
| `rate-limited by` | Too many requests to that site. Wait the time it says. |

## Better results from GitHub

Without a key, GitHub allows few searches. Name a variable that holds a token, in your settings file:

```jsonc
{
  "web": {
    "sources": {
      "github-repos": { "key_env": "GITHUB_TOKEN" },
      "github-issues": { "key_env": "GITHUB_TOKEN" }
    }
  }
}
```

`/web sources` shows each site and whether it needs a key.

## Pages can lie

A web page can hold text that tries to give the model orders. Haecceity marks everything from the web as data, and asks before it opens an address that could carry something out, in every mode except yolo. A model can still be fooled. Look at what it wants to do after it read a page you do not know.

## The background reader

Haecceity can also read the pages that link to those you used, to find them faster later. This is off. `/web crawl 30` does it for 30 minutes.
