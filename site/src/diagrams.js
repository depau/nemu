// Diagrams in Markdown, ```mermaid and ```dot, become pictures while the site is built. GitHub draws mermaid itself, but not dot.
import { existsSync, readFileSync } from 'node:fs'
import { createRequire } from 'node:module'
import { Graphviz } from '@hpcc-js/wasm-graphviz'
import { chromium } from 'playwright-core'

const color = { ink: '#17191f', bark: '#6d3620', mint: '#c9f2d5', pink: '#f5b8d2', paper: '#f6fbf7' }

// Mermaid measures its texts in a browser. The one that is installed is enough, also on the computers of GitHub Actions.
const browsers = [process.env.CHROME, '/usr/bin/google-chrome', '/usr/bin/google-chrome-stable', '/usr/bin/chromium', '/usr/bin/chromium-browser']
async function mermaid(source, id) {
  // ponytail: a browser for each diagram, share one when there are dozens
  const executablePath = browsers.find(path => path && existsSync(path))
  const browser = await chromium.launch(executablePath ? { executablePath } : { channel: 'chrome' })
  try {
    const page = await browser.newPage({ viewport: { width: 1000, height: 1000 } })
    await page.setContent('<!doctype html><body></body>')
    const font = readFileSync('public/fonts/fira-sans-400.woff2', 'base64')
    await page.addStyleTag({ content: `@font-face { font-family: "Fira Sans"; src: url(data:font/woff2;base64,${font}) }` })
    await page.addScriptTag({ path: createRequire(import.meta.url).resolve('mermaid/dist/mermaid.min.js') })
    return await page.evaluate(async ({ source, id, color }) => {
      await document.fonts.load('16px "Fira Sans"')
      window.mermaid.initialize({ startOnLoad: false, theme: 'base', fontFamily: '"Fira Sans", sans-serif', flowchart: { useMaxWidth: false }, sequence: { useMaxWidth: false },
        themeVariables: { fontSize: '16px', background: color.paper, primaryColor: color.mint, primaryTextColor: color.ink, primaryBorderColor: color.bark, secondaryColor: color.pink,
          tertiaryColor: '#fff', lineColor: color.bark, textColor: color.ink, edgeLabelBackground: color.paper, noteBkgColor: color.pink, noteBorderColor: color.bark } })
      const draw = async text => {
        const { svg } = await window.mermaid.render(id, text)
        document.body.innerHTML = svg
        return { svg: new XMLSerializer().serializeToString(document.body.firstElementChild), width: document.body.firstElementChild.viewBox.baseVal.width }
      }
      // One that is much wider than the page is easier to read from left to right.
      const first = await draw(source), turned = source.replace(/^(\s*(?:flowchart|graph)\s+)(?:TD|TB)\b/, '$1LR')
      if (first.width <= 800 || turned === source) return first.svg
      const second = await draw(turned)
      return second.width < first.width ? second.svg : first.svg
    }, { source, id, color })
  } finally {
    await browser.close()
  }
}

async function dot(source) {
  const look = `graph [bgcolor=transparent fontname=Arial color="${color.bark}"]
    node [fontname=Arial fontsize=14 shape=box style=filled fillcolor="${color.mint}" color="${color.bark}" fontcolor="${color.ink}"]
    edge [fontname=Arial fontsize=13 color="${color.bark}" fontcolor="${color.ink}"]`
  const svg = (await Graphviz.load()).dot(source.replace('{', () => `{\n${look}\n`))
  return svg.slice(svg.indexOf('<svg')).replace(/ id="[^"]*"/g, '').replace(/(width|height)="([\d.]+)pt"/g, (_, side, points) => `${side}="${Math.round(points * 4 / 3)}"`)
}

const engines = { mermaid, dot, graphviz: dot, gv: dot }
export const isDiagram = language => Object.hasOwn(engines, language)

/** The picture as SVG. Fails if the source has a fault. */
export const draw = (language, source, id = 'diagram') => engines[language](source, id)
