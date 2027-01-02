// The phones, from the files in models/ and docs/design/. Nothing about a phone is written down here.
import { existsSync, readdirSync, readFileSync } from 'node:fs'

const downloads = JSON.parse(readFileSync('../models/downloads.json', 'utf8')).models

// These run, but are only in the nightly builds yet. Empty this with the next release.
const NEXT = ['rm146', 'rm217', 'rm303']

export const phones = readdirSync('../models').filter(name => name.endsWith('.kdl')).map(file => {
  const stem = file.slice(0, -4)
  const [, code, rest] = readFileSync(`../models/${file}`, 'utf8').match(/^model "([^"]+)"(.*)/m)
  const said = name => rest.match(new RegExp(`\\b${name}="([^"]+)"`))[1]
  return { stem, next: NEXT.includes(stem), code, name: said('name'), family: said('family'), skin: existsSync(`../docs/design/${stem}.svg`), downloads: downloads[code] }
}).sort((a, b) => a.name < b.name ? -1 : 1)

/** The generations of the handbook by their folder in docs/os, and the family that their phones have in models/. */
export const generations = {
  dct3: { name: 'DCT3', family: 'dct3' },
  bb5: { name: 'BB5', family: 'rap' },
}

export const generation = family => Object.values(generations).find(its => its.family === family)

/** The first chapter about a family, or nothing. */
export function firstChapter(family) {
  const part = Object.keys(generations).find(name => generations[name].family === family)
  return part && `handbook/${part}/${readdirSync(`../docs/os/${part}`).filter(name => name.endsWith('.md')).sort()[0].slice(0, -3)}/`
}
