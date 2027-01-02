# The website

[depau.github.io/nemu](https://depau.github.io/nemu/), made with [Astro](https://astro.build) and, for the docs, [Starlight](https://starlight.astro.build). GitHub Actions builds and publishes it for each change on `main` and after each release: [pages.yml](../.github/workflows/pages.yml).

## Build it here

It needs Node 22.12 or newer, git, Chrome or Chromium (to draw the Mermaid diagrams, `CHROME` can name another one), and a file that says what the latest release has:

```sh
cd site
npm ci
gh release view -R depau/nemu --json tagName,publishedAt,assets > release.json
npm run dev       # while you write: http://localhost:4321/nemu/, without search
npm run build     # the whole site into dist/, with a check of all links
npm run preview   # shows dist/
npm test          # does it still draw diagrams, and has the README the same links?
```

The web version of the app, under `app/`, is not part of this build.

## Where things come from

- **Docs**: every Markdown file in [docs](../docs) and [models](../models), except the release notes. They need nothing for the website: the title is the first heading, the order is that of the file names, and a new file is in the side navigation by itself. Links between files become links of the site, and a link to nowhere stops the build. [src/markdown.js](src/markdown.js) does this, and the evidence marks of the handbook too. The groups of the side navigation are in [astro.config.mjs](astro.config.mjs).
- **Diagrams**: a block with ` ```mermaid ` or ` ```dot ` (Graphviz) in a document becomes a picture in the colours of the site, and one with a fault stops the build. GitHub draws only Mermaid itself. See [src/diagrams.js](src/diagrams.js).
- **Phones and firmware**: the KDL files and `downloads.json` in [models](../models), the skins in [docs/design](../docs/design). A new phone needs `released=` in its KDL file, as all lists are in that order, and a state for each row in [src/works.js](src/works.js). Without them the site is not built. A new generation of the handbook needs a line in [src/phones.js](src/phones.js).
- **Start page and download page**: [src/pages](src/pages), with the versions and sizes of `release.json`. The links to Obtainium are made in [src/obtainium.js](src/obtainium.js), also those of the main README.
- **Colours and fonts**: [src/styles/look.css](src/styles/look.css), for all pages. Only the docs have a dark theme, its colours are in [src/styles/docs.css](src/styles/docs.css).
