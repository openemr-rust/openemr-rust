# openemr-rust.github.io

The website for [openemr-rust](https://github.com/openemr-rust/openemr-rust):
<https://openemr-rust.github.io>.

Built with [SvelteKit](https://svelte.dev/docs/kit) and the
[Lily Design System](https://github.com/LilyDesignSystem), prerendered to
static files by `@sveltejs/adapter-static`, for GitHub Pages. Modelled on
the openehr-rust site.

## What this directory is, and is not

It is a **renderer**. The repository is the source of truth: every page is a
Markdown file copied verbatim from it, so a page here and the file a reader
sees on GitHub are the same document. No page content is written here except
the overview at `/` and the list at `/project/`.

A documentation fix belongs in the repository's own file, not in
`content/`. Edit the file, then re-run the sync.

## Content

`bin/sync-content.mjs` copies Markdown into `content/` at the same relative
paths. `content/` is committed so the site builds standalone; CI re-syncs
before it builds, so a commit that changes a document need not touch
`content/`. Sync before publishing.

| Site | Source |
| --- | --- |
| `/spec/`, `/spec/<area>/` | `spec/index.md`, `spec/<area>/index.md` |
| `/spec/<area>/<page>/` | `spec/<area>/<page>.md` |
| `/project/<name>/` | `README.md`, `plan.md`, `tasks.md` and the other root documents listed in `src/lib/paths.js` |

```sh
pnpm run sync      # re-copy the Markdown into content/
OPENEMR_RUST=/path/to/openemr-rust pnpm run sync
```

`src/lib/paths.js` rewrites the links inside the Markdown: a link to a page
the site publishes becomes a site route, and a link to anything else (source
code, an example, the licence) becomes a link to that file on GitHub.

`/llms.txt` and `/sitemap.xml` are built from the same list of pages, so
neither needs editing when a document is added.

## Design system

`bin/sync-lily.mjs` vendors the Lily components, helpers and themes the site
uses, and records the source commit in `src/lib/lily/VENDOR.md`. Those files
are copies: change them upstream in Lily, then re-run `pnpm run sync:lily`.

## Develop

```sh
pnpm install
pnpm run dev        # http://localhost:5173
pnpm run test       # node --test: link rewriting, Markdown rendering, and that
                    # every link in content/ reaches a page or a repository file
pnpm run build      # prerender to build/
pnpm run test:a11y  # axe-core over every built page, light and dark (needs
                    # pnpm exec playwright install chromium)
pnpm run preview    # serve build/ as GitHub Pages will
```

## Deploy

GitHub serves `https://openemr-rust.github.io` from the repository
[`openemr-rust/openemr-rust.github.io`](https://github.com/openemr-rust/openemr-rust.github.io),
created 2026-12-15, which holds this directory as its own history.
`scripts/publish-site.sh` pushes this directory of `main` there, and
`.github/workflows/deploy.yml` builds on every push to its `main` and
publishes `build/` to GitHub Pages (**Pages → Source: GitHub Actions**). `paths.base` stays empty because such a repository is served
from the root, and `static/.nojekyll` stops Jekyll dropping `_app/`.

## Licence

The site code is GPL-3.0-or-later, as the rest of the repository. The
vendored Lily files are MIT, from the Lily Design System.
