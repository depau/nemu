import { existsSync, readdirSync } from 'node:fs'
import starlight from '@astrojs/starlight'
import { unified } from '@astrojs/markdown-remark'
import { defineConfig } from 'astro/config'
import { generations } from './src/phones.js'
import { diagrams, evidence, page, repository } from './src/markdown.js'

/** The Markdown files of some folders of the repository, as items of the side navigation. */
const pages = (...folders) => folders.filter(folder => existsSync(`../${folder}`)).flatMap(folder => readdirSync(`../${folder}`).sort()
  .filter(name => name.endsWith('.md')).map(name => ({ slug: page(`${folder}/${name}`) })))
/** These first and those last, the others between them by name. */
function order(items, first, last) {
  const rank = ({ slug }) => first.includes(slug) ? first.indexOf(slug) - first.length : last.indexOf(slug) + 1
  return items.sort((a, b) => rank(a) - rank(b) || a.slug.localeCompare(b.slug))
}

const handbook = readdirSync('../docs/os', { withFileTypes: true }).filter(entry => entry.isDirectory()).map(entry => entry.name)
  .sort((a, b) => Object.keys(generations).indexOf(a) - Object.keys(generations).indexOf(b))

export default defineConfig({
  site: 'https://depau.github.io',
  base: '/nemu',
  trailingSlash: 'always',
  prefetch: false, // Starlight turns it on, with a script on every page
  redirects: { '/docs/': '/nemu/handbook/', '/firmware-links/': '/nemu/specs/' },
  markdown: { processor: unified({ smartypants: false, remarkPlugins: [repository, diagrams], rehypePlugins: [evidence] }) },
  vite: { server: { fs: { allow: ['..'] } } },
  integrations: [starlight({
    title: 'Nemu',
    favicon: '/icon.svg',
    customCss: ['./src/styles/docs.css', './src/styles/evidence.css'],
    components: {
      Header: './src/components/docs/Header.astro',
      MarkdownContent: './src/components/docs/MarkdownContent.astro',
      PageFrame: './src/components/docs/PageFrame.astro',
      Sidebar: './src/components/docs/Sidebar.astro',
    },
    disable404Route: true,
    editLink: { baseUrl: 'https://github.com/depau/nemu/edit/main/site/' },
    expressiveCode: {
      themes: ['github-dark', 'github-light'],
      styleOverrides: { codeBackground: 'var(--sl-color-black)', frames: { terminalBackground: 'var(--sl-color-black)', terminalTitlebarBackground: 'var(--sl-color-gray-6)' } },
    },
    sidebar: [
      { label: 'Handbook', items: [
        { slug: 'handbook', label: 'About the handbook' },
        ...handbook.map(name => ({ label: generations[name]?.name ?? name.toUpperCase(), items: pages(`docs/os/${name}`) })),
        ...order(pages('docs/os').filter(({ slug }) => slug !== 'handbook'), ['handbook/generations'], ['handbook/sources']),
      ] },
      { label: 'Project', items: order(pages('docs', 'models', 'docs/design').filter(({ slug }) => slug !== 'docs/findings'),
        ['docs/phones-as-data', 'docs/models', 'docs/architecture', 'docs/jit', 'docs/hardware-bringup'], ['docs/credits']) },
      { label: 'Research notes', collapsed: true, items: order(pages('docs/research', 'docs/bringup', 'docs/re').concat({ slug: 'docs/findings' }), ['docs/findings'], []) },
    ],
  })],
})
