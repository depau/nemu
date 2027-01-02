// The phones, from the files in models/ and docs/design/, in the order in which every page shows them.
import { existsSync, readdirSync, readFileSync } from 'node:fs'
import { readPhone } from './scripts/kdl.js'

const downloads = JSON.parse(readFileSync('../models/downloads.json', 'utf8')).models

// These run, but are only in the nightly builds yet. Empty this with the next release.
const NEXT = ['rm146', 'rm217', 'rm303']

// Where the months in the files come from, `released=` in models/: when a phone was first sold, not when it was announced. Where a
// source has only a quarter, it is the first month of that.
//   8210   1999-11  Wikipedia, lpcwiki. In shops before 16 December: itavisen.no
//   3310   2000-10  fourth quarter: Nokia, 1 September 2000. The BBC says September, which is the day of the announcement
//   3330   2001-04  second quarter: Nokia, 21 March 2001
//   3410   2002-07  third quarter: Wikipedia, lpcwiki. phoneinfo.co.uk says June
//   5300   2006-10  fourth quarter: Phone Scoop, PhoneArena. Nokia, 27 September: "within weeks"
//   6300   2007-01  GSMArena, Wikipedia
//   5310   2007-10  GSMArena; fourth quarter: Nokia, 29 August 2007. Wikipedia's box says September, its text October
//   5130   2009-02  Wikipedia, lpcwiki. PhoneArena says 31 March
//   2700c  2009-07  GSMArena, Wikipedia, PhoneArena. Nokia had planned the second quarter

/** The generations, oldest first, by the folder of their handbook in docs/os: the family in models/, and a name for everybody. */
export const generations = {
  dct3: { name: 'DCT3', family: 'dct3', title: 'Monochrome' },
  bb5: { name: 'BB5', family: 'rap', title: 'Series 40' },
}

export const phones = readdirSync('../models').filter(name => name.endsWith('.kdl')).map(file => {
  const stem = file.slice(0, -4)
  const { code, name, family, released } = readPhone(readFileSync(`../models/${file}`, 'utf8'))
  if (!released) throw new Error(`models/${file} does not say when the ${name} was released`)
  return { stem, next: NEXT.includes(stem), code, name, short: name.match(/\d+/)[0] + (name.endsWith(' classic') ? 'c' : ''), family, released, year: released.slice(0, 4),
    generation: Object.keys(generations).find(key => generations[key].family === family), skin: existsSync(`../docs/design/${stem}.svg`), downloads: downloads[code] }
}).sort((a, b) => Object.keys(generations).indexOf(a.generation) - Object.keys(generations).indexOf(b.generation) || (a.released < b.released ? -1 : 1))

/** The phones of each generation, in the same order, with the years of the first and the last one. */
export const groups = Object.entries(generations).map(([key, its]) => {
  const inside = phones.filter(phone => phone.generation === key)
  return { ...its, key, phones: inside, years: `${inside[0].year} to ${inside.at(-1).year}` }
})

export const generation = family => Object.values(generations).find(its => its.family === family)

/** The first chapter about a family, or nothing. */
export function firstChapter(family) {
  const part = Object.keys(generations).find(name => generations[name].family === family)
  return part && `handbook/${part}/${readdirSync(`../docs/os/${part}`).filter(name => name.endsWith('.md')).sort()[0].slice(0, -3)}/`
}
