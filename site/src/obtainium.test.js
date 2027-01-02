import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import test from 'node:test'
import { nightly, stable } from './obtainium.js'

test('README.md has the same links to Obtainium as the website', () => {
  const links = readFileSync(new URL('../../README.md', import.meta.url), 'utf8').match(/https:\/\/apps\.obtainium\.imranr\.dev\/[^)\s]+/g)
  assert.deepEqual(links, [stable, nightly], 'print them with: node src/obtainium.js')
})
