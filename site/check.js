// Checks a built site: every link to a page, a file or a heading of the site leads somewhere, every page is at most three
// clicks from the start page, and the firmware and the docs are linked from where people look for them.
//     node check.js FOLDER
import { existsSync, readdirSync, readFileSync } from 'node:fs'
import { join } from 'node:path'
import { generations, phones } from './src/phones.js'

const folder = process.argv[2], origin = 'https://depau.github.io', base = '/nemu/'
const faults = []
const entities = { amp: '&', quot: '"', lt: '<', gt: '>', '#39': "'", '#38': '&', '#x26': '&', '#x27': "'" }
const plain = text => text.replace(/&(#?\w+);/g, (all, name) => entities[name] ?? all)

const pages = new Map(readdirSync(folder, { recursive: true }).filter(name => name.endsWith('.html') && !name.startsWith('app/')).map(name => {
  const html = readFileSync(join(folder, name), 'utf8'), address = base + name.replace(/(^|\/)index\.html$/, '$1')
  return [address, { address, html, ids: new Set([...html.matchAll(/\sid="?([^"\s>]+)/g)].map(([, id]) => plain(id))), links: new Set() }]
}))

for (const { address, html, links } of pages.values()) {
  if (/data-language="?(mermaid|dot|graphviz|gv)\b/.test(html)) faults.push(`${address}: a diagram is there as text`)
  const attributes = html.replace(/<(script|style)\b[^]*?<\/\1>/g, tag => tag.slice(0, tag.indexOf('>') + 1)).matchAll(/<(\w+)[^>]*?\s(?:href|src)=(?:"([^"]*)"|([^\s>]+))/g)
  for (const [, tag, quoted, bare] of attributes) {
    const url = new URL(plain(quoted ?? bare), origin + address)
    if (url.origin !== origin || tag === 'a' && !url.pathname.startsWith(base)) continue
    const path = decodeURI(url.pathname), target = pages.get(path)
    if (path.startsWith(`${base}app/`)) continue // comes from another build
    if (!target && !(!path.endsWith('/') && existsSync(join(folder, path.slice(base.length))))) faults.push(`${address}: no such page: ${url.pathname}`)
    else if (target && url.hash && !target.ids.has(decodeURIComponent(url.hash.slice(1)))) faults.push(`${address}: no such heading: ${url.pathname}${url.hash}`)
    if (target && tag === 'a') links.add(path)
  }
}

const clicks = new Map([[base, 0]])
for (const [address, count] of clicks) for (const link of pages.get(address).links) if (!clicks.has(link)) clicks.set(link, count + 1)
for (const { address, html } of pages.values()) {
  if (address.endsWith('404.html') || html.includes('http-equiv="refresh"')) continue
  if (!(clicks.get(address) <= 3)) faults.push(`${address}: ${clicks.get(address) ?? 'no'} clicks from the start page`)
}

const needs = (address, link, html = pages.get(address).html) => html.includes(`"${link}"`) || faults.push(`${address}: no link to ${link}`)
const start = pages.get(base).html
needs(base, 'specs/', start.slice(start.indexOf('You need the firmware')).split('</section>')[0])
needs(base, 'handbook/', start.slice(start.indexOf('<main>')))
for (const { address, html } of pages.values()) {
  if (html.includes('http-equiv="refresh"')) continue
  for (const link of ['specs', 'handbook']) for (const part of [/<div class="site-header[^]*?<\/nav>/, /<footer class="site-footer[^]*?<\/footer>/]) needs(address, `${base}${link}/`, html.match(part)?.[0] ?? '')
}
if (!pages.get(`${base}firmware-links/`)?.html.includes(`url=${base}specs/`)) faults.push('the old address firmware-links/ does not lead to the phones')
// specs.js makes the links on the page of one phone from these.
const specs = pages.get(`${base}specs/`).html
for (const phone of phones) {
  const card = specs.split('<li ').find(text => text.includes(`?phone=${phone.stem}"`)) ?? ''
  if (Object.values(generations).some(({ family }) => family === phone.family) && !/data-handbook="handbook\//.test(card)) faults.push(`specs of ${phone.name}: no link to the docs`)
}

if (faults.length) {
  console.error([...new Set(faults)].join('\n'))
  process.exit(1)
}
console.log(`${pages.size} pages, all links lead somewhere, at most ${Math.max(...clicks.values())} clicks from the start page`)
