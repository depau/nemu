// The same links in the header, the menu of a narrow screen and the foot of every page
const base = '/nemu/'
export const github = 'https://github.com/depau/nemu'
export const links = [['Phones', `${base}specs/`], ['Docs', `${base}handbook/`], ['Download', `${base}download/`], ['Source code', github]]

/** The section that a page is in, for `aria-current`. */
export function current(address, path) {
  if (address === path) return 'page'
  const others = { [`${base}handbook/`]: `${base}docs/`, [`${base}specs/`]: `${base}firmware-links/` }
  return path.startsWith(address) || path.startsWith(others[address]) ? 'true' : undefined
}
