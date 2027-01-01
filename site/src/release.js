// What the latest release has. Make release.json with: gh release view -R depau/nemu --json tagName,publishedAt,assets > release.json
import { readFileSync } from 'node:fs'

const release = JSON.parse(readFileSync('release.json', 'utf8'))
const sizes = new Map(release.assets.map(({ name, size }) => [name, size]))

export const version = release.tagName.replace(/^v/, '')
export const date = new Date(release.publishedAt).toLocaleDateString('en-GB', { day: 'numeric', month: 'long', year: 'numeric', timeZone: 'UTC' })

/** The address of a file of the release. Without the file there is no website. */
export function asset(name) {
  if (!sizes.has(name)) throw new Error(`${release.tagName} has no ${name}`)
  return `https://github.com/depau/nemu/releases/download/${release.tagName}/${name}`
}
export const file = ending => asset(`nemu-${version}${ending}`)
export const size = ending => `${Math.round(sizes.get(`nemu-${version}${ending}`) / 1e6)}\u00A0MB`
