// What makes pages of the Markdown files of the repository. They stay as GitHub shows them, without front matter.
import { existsSync, statSync } from 'node:fs'
import { dirname, relative, resolve } from 'node:path'
import { toString } from 'hast-util-to-string'
import { h } from 'hastscript'
import { visitParents } from 'unist-util-visit-parents'
import { draw, isDiagram } from './diagrams.js'

const root = resolve('..'), github = 'https://github.com/depau/nemu'

/** Where a file of the repository is on this site, or nothing if it has no page. */
export function page(file) {
  if (!/^(docs|models)\/.*\.md$/.test(file) || file.startsWith('docs/releases/')) return
  return file.replace(/(\/README)?\.md$/, '').replace(/^docs\/os\b/, 'handbook').replace(/^models\b/, 'docs/models')
}

/** The address of a file or folder: its page, or GitHub. */
function address(target) {
  const file = relative(root, target)
  return page(file) ? `/nemu/${page(file)}/` : `${github}/${statSync(target).isDirectory() ? 'tree' : 'blob'}/main/${file}`
}

/** remark: the title is above the text already, and links between files become links of the site. */
export function repository() {
  return (tree, file) => {
    const title = tree.children.findIndex(node => node.type === 'heading' && node.depth === 1)
    if (title >= 0) tree.children.splice(title, 1)
    if (relative(root, file.path) === 'docs/os/README.md') {
      // The side navigation has the chapters.
      const from = tree.children.findIndex(node => node.type === 'heading' && node.children[0].value === 'The chapters')
      const length = tree.children.slice(from + 1).findIndex(node => node.type === 'heading' && node.depth === 2)
      if (from < 0 || length < 0) file.fail('The section "The chapters" is gone, src/markdown.js leaves it out')
      tree.children.splice(from, length + 1)
    }
    visitParents(tree, ['link', 'definition', 'inlineCode'], (node, parents) => {
      if (node.type === 'inlineCode') {
        // Files of the repository that the text only names
        const target = resolve(root, node.value)
        if (!/^(crates|docs|models)\/\S+$/.test(node.value) || !existsSync(target) || parents.some(({ type }) => /^(link|heading)/.test(type))) return
        const { children } = parents.at(-1)
        children[children.indexOf(node)] = { type: 'link', url: address(target), children: [node] }
      } else if (!/^(\w+:|#|\/)/.test(node.url)) {
        const [path, hash] = node.url.split('#'), target = resolve(dirname(file.path), decodeURI(path))
        if (!existsSync(target)) file.fail(`No such file: ${node.url}`, node)
        node.url = address(target) + (hash ? `#${hash}` : '')
      }
    })
  }
}

const meanings = { H: 'Seen on hardware, or two or more sources', M: 'From the firmware, or a single source', I: 'Inferred' }
const INSIDE = String.raw`(?:[^\[\]]|\[(?:[^\[\]]|\[[^\[\]]*\])*\])*` // brackets in brackets
// The sign stays on the line of the word before it, and the dot after it too.
const MARK = new RegExp(String.raw`(?:([^\s\uE000-\uF8FF]{0,24}) )?\[([HMI])(?:[ ,:](${INSIDE}))?\]([.,;:)]*)`, 'g')

const sign = (tag, id, title) => h('button', { type: 'button', class: `mark ${tag}`, popovertarget: id, ariaLabel: meanings[tag], title }, `[${tag}]`)
const tip = (id, ...words) => h('span', { class: 'tip', popover: 'auto', id, 'data-pagefind-ignore': '' }, words)

/** remark: diagrams become pictures, with their source as the text for those who cannot see them. */
export function diagrams() {
  return async (tree, file) => {
    const blocks = []
    visitParents(tree, 'code', (node, parents) => { if (isDiagram(node.lang)) blocks.push([node, parents.at(-1).children]) })
    for (const [i, [node, siblings]] of blocks.entries()) {
      const svg = await draw(node.lang, node.value, `diagram-${i + 1}`).catch(error => file.fail(`This ${node.lang} diagram cannot be drawn: ${error.message}`, node))
      // A wide one may shrink a little to fit, and scrolls from there.
      const width = Number(svg.match(/viewBox="\S+ \S+ (\S+)/)[1])
      siblings.splice(siblings.indexOf(node), 1,
        { type: 'html', value: `<figure class="diagram not-content"><div role="img" aria-label="Diagram. Its text follows." tabindex="0" style="--least: ${Math.round(width * .8)}px">${svg}</div></figure>` },
        { type: 'html', value: '<details><summary>The diagram as text</summary>' }, { type: 'code', lang: 'text', value: node.value }, { type: 'html', value: '</details>' })
    }
  }
}

/** rehype, for the handbook: [H], [M: source] and so on become signs, each with a popover that says what it means and the source. */
export function evidence() {
  return (tree, file) => {
    if (!file.path.startsWith(`${root}/docs/os/`)) return
    let count = 0
    const elements = []
    visitParents(tree, 'element', (node, parents) => {
      if (![node, ...parents].some(({ tagName }) => /^(pre|code|h\d)$/.test(tagName))) elements.push(node)
    })
    for (const element of elements) {
      // As one text, where each child that is not text is one character
      const others = [], flat = element.children.map(child => child.type === 'text' ? child.value : String.fromCharCode(0xE000 + others.push(child) - 1)).join('')
      const nodes = text => text.split(/([\uE000-\uF8FF])/).filter(Boolean).map(part => others[part.charCodeAt(0) - 0xE000] ?? { type: 'text', value: part })
      const made = []
      let end = 0
      for (const [all, word, tag, said = '', after] of flat.matchAll(MARK)) {
        const source = nodes(said.trim().replace(MARK, (_, before, inner, its, rest) => `${before ?? ''} (${meanings[inner].toLowerCase()}${its ? `: ${its.trim()}` : ''})${rest}`)
          .replace(/^same(?=,|$)/, 'same source as the sign before'))
        const at = flat.indexOf(all, end), id = said ? `mark-${++count}` : `mark-${tag}`
        made.push(...nodes(flat.slice(end, at)), h('span', { class: 'whole' }, word == null ? '' : `${word} `,
          sign(tag, id, meanings[tag] + (said ? `: ${toString({ type: 'root', children: source })}` : '')),
          said ? tip(id, ' ', h('b', meanings[tag]), ' ', source) : '', after))
        end = at + all.length
      }
      if (made.length) element.children = [...made, ...nodes(flat.slice(end))]
    }
    tree.children.push(...Object.entries(meanings).map(([tag, words]) => tip(`mark-${tag}`, h('b', words))))
  }
}
