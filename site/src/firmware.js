// The downloads of models/downloads.json as the app shows them. .github/scripts/test_site_firmware.py compares the pages with the file.

// The app's everyday names where the browser's own are others
const everyday = { bn: 'Bengali', 'bn-BD': 'Bengali (Bangladesh)', nb: 'Norwegian Bokmål', tl: 'Tagalog', 'zh-CN': 'Chinese (simplified)', 'zh-HK': 'Chinese (Hong Kong)', 'zh-TW': 'Chinese (traditional)' }
const names = new Intl.DisplayNames('en', { type: 'language', languageDisplay: 'standard' })
export const language = tag => everyday[tag] ?? names.of(tag)

const order = (a, b) => a < b ? -1 : a > b ? 1 : 0
export const languages = tags => tags.map(language).sort((a, b) => b.startsWith('English') - a.startsWith('English') || order(a, b))

/** Like downloads::order: by the numbers in it, not by the alphabet. */
function byVersion(a, b) {
  const numbers = version => version.split('.').map(part => /^\d+$/.test(part) ? Number(part) : 0)
  const [x, y] = [numbers(a), numbers(b)]
  for (let i = 0; i < Math.max(x.length, y.length); i++) if (x[i] !== y[i]) return (x[i] ?? -1) - (y[i] ?? -1)
  return 0
}

/** Like downloads::variants: the smallest file for each version and product, the newest version first. */
export function variants(model) {
  const chosen = new Map()
  const all = model.sources.flatMap(source => source.files.flatMap(file => file.variants.map(variant => ({ variant, file, source, product: variant.product ?? '' }))))
  for (const row of all.sort((a, b) => a.file.size - b.file.size)) {
    const key = JSON.stringify([row.variant.version.split('.').map(Number), row.product])
    if (!chosen.has(key)) chosen.set(key, row)
  }
  return [...chosen.values()].sort((a, b) => byVersion(b.variant.version, a.variant.version) || order(a.product, b.product))
}

export function suggested(model) {
  const rows = variants(model)
  return (model.suggested ?? []).map(id => rows.find(({ variant, product }) => [product, variant.version].filter(Boolean).join(' ') === id))
}

const encode = text => encodeURIComponent(text).replace(/[!'()*]/g, sign => `%${sign.charCodeAt(0).toString(16).toUpperCase()}`)
export function address(source, file) {
  const name = encode(file.name)
  return source.address.replace('{file}', () => source.address.split('{file}')[0].includes('?') ? encode(name) : name)
}
export const host = source => new URL(source.address.replace('{file}', '')).hostname

/** The same rounding and units as in Add firmware. */
export const size = count => count < 9_950_000 ? `${(Math.floor((count + 50_000) / 100_000) / 10).toFixed(1)} MB` : `${Math.floor((count + 500_000) / 1_000_000)} MB`
