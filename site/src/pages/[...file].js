// Files of the repository as they are: the skins, the phones' own files, the licences of the fonts, and the pictures, which had these
// addresses before there were smaller ones.
import { readdirSync, readFileSync } from 'node:fs'
import { phones } from '../phones.js'

export const getStaticPaths = () => [
  ...phones.filter(phone => phone.skin).map(({ stem }) => [`phones/${stem}.svg`, `docs/design/${stem}.svg`]),
  ...phones.map(({ stem }) => [`specs/models/${stem}.kdl`, `models/${stem}.kdl`]),
  ...readdirSync('../docs/licenses').filter(name => name.startsWith('OFL-')).map(name => [`fonts/${name}`, `docs/licenses/${name}`]),
  ...['2700-classic', '3310', '3410'].map(name => [`phones/${name}.png`, `docs/pictures/${name}.png`]),
].map(([file, source]) => ({ params: { file }, props: { source } }))

const types = { png: 'image/png', svg: 'image/svg+xml' }
export const GET = ({ props: { source } }) =>
  new Response(readFileSync(`../${source}`), { headers: { 'content-type': types[source.split('.').pop()] ?? 'text/plain; charset=utf-8' } })
