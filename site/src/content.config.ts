import { execFileSync } from 'node:child_process'
import { readFileSync } from 'node:fs'
import { relative, resolve } from 'node:path'
import { defineCollection } from 'astro:content'
import { i18nLoader } from '@astrojs/starlight/loaders'
import { docsSchema, i18nSchema } from '@astrojs/starlight/schema'
import { glob } from 'astro/loaders'
import { page } from './markdown.js'
import { generations } from './phones.js'

const root = resolve('..')
const files = glob({ base: '..', pattern: ['docs/**/*.md', 'models/*.md', '!docs/releases/**'], generateId: ({ entry }) => page(entry)! })

// When each file was last changed: the log has the newest first.
const changed = new Map<string, Date>()
let date = new Date()
for (const line of execFileSync('git', ['log', '--format=t:%cI', '--name-only', '--', 'docs', 'models'], { cwd: root, encoding: 'utf8', maxBuffer: 1e8 }).split('\n')) {
  if (line.startsWith('t:')) date = new Date(line.slice(2))
  else if (line && !changed.has(line)) changed.set(line, date)
}

/** What a file of Starlight has as front matter, from the file itself and its place. */
function about(path: string) {
  const file = relative(root, path), text = readFileSync(path, 'utf8')
  const words = (line: string) => line.replace(/!?\[([^\]]*)\]\([^)]*\)/g, '$1').replace(/[`*\\]/g, '').trim()
  const title = words(text.match(/^# (.+)/m)![1]), number = file.match(/\/(\d\d?[a-z]?)-[^/]*$/)?.[1].replace(/^0/, '')
  const first = words(text.replace(/^# .+/m, '').match(/^[A-Za-z*`[].*(\n.+)*/m)?.[0] ?? '').replace(/\[[HMI][^\]]*\]|\s+/g, ' ')
  const generation = generations[file.match(/^docs\/os\/(\w+)\//)?.[1] as keyof typeof generations]?.name
  return {
    // Both generations have a chapter "Hardware", and search shows only the title.
    title: generation && !title.includes(generation) ? `${title} (${generation})` : title,
    description: first.length > 200 ? `${first.slice(0, 200).replace(/ \S*$/, '')} …` : first,
    lastUpdated: changed.get(file),
    sidebar: { label: number ? `${number}. ${title}` : title },
    banner: /^docs\/(research|bringup|re|findings)\b/.test(file)
      ? { content: 'These are raw notes from the time of the work. Parts of them may be outdated. What we know today is in the <a href="/nemu/handbook/">handbook</a>.' } : undefined,
  }
}

export const collections = {
  docs: defineCollection({
    loader: { ...files, load: context => files.load({ ...context, parseData: entry => context.parseData({ ...entry, data: { ...about(entry.filePath!), ...entry.data } as any }) }) },
    schema: docsSchema(),
  }),
  i18n: defineCollection({ loader: i18nLoader(), schema: i18nSchema() }),
}
