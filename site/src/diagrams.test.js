import assert from 'node:assert/strict'
import test from 'node:test'
import { draw } from './diagrams.js'

const good = {
  'a flowchart, also without blanks': ['mermaid', 'flowchart TD\n  A[Power key]-.->B((Kernel))\n  B-->|hot & cold|C{Ready?}', ['Power key', 'Kernel', 'hot &amp; cold', 'Ready?']],
  'a sequence': ['mermaid', 'sequenceDiagram\n  CPU->>DSP: alive?\n  DSP-->>CPU: yes', ['CPU', 'DSP', 'alive?', 'yes']],
  'states': ['mermaid', 'stateDiagram-v2\n  [*] --> Asleep\n  Asleep --> Awake: key', ['Asleep', 'Awake', 'key']],
  'dot': ['dot', 'digraph { NOLO -> MCUSW [label="checks it"] }', ['NOLO', 'MCUSW', 'checks it']],
}
for (const [name, [language, source, words]] of Object.entries(good)) test(`draws ${name}`, async () => {
  const svg = await draw(language, source)
  assert.match(svg, /^<svg/)
  for (const word of words) assert.ok(svg.includes(word), `no "${word}" in the picture`)
})

for (const [language, source] of [['mermaid', 'flowchart TD\n  A[[broken --> '], ['mermaid', 'nonsense'], ['dot', 'digraph { a -> ']])
  test(`refuses a faulty ${language}: ${JSON.stringify(source)}`, () => assert.rejects(draw(language, source)))
