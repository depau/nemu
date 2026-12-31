// The specs of a phone, made from its KDL file and nothing else. The words here are for kinds of parts and facts, never
// for a single phone. What this page does not know, it shows under the name that it has in the file.
import { Mistake, readPhone } from './kdl.js'

// ---- Small helpers ----

function element(tag, attributes = {}, ...children) {
  const made = tag === 'svg' || drawn.has(tag) ? document.createElementNS('http://www.w3.org/2000/svg', tag) : document.createElement(tag)
  for (const [name, value] of Object.entries(attributes)) if (value != null) made.setAttribute(name, value)
  made.append(...children.flat(Infinity).filter(child => child != null && child !== false))
  return made
}
const drawn = new Set(['g', 'rect', 'path', 'circle', 'text', 'line', 'title'])
const code = text => element('code', {}, text)
const quiet = (...text) => element('span', { class: 'quiet' }, ...text)
const plural = (count, one) => `${count} ${one}${count === 1 ? '' : 's'}`

const isNumber = value => typeof value?.number === 'number'
const numbers = (values, count) => values.every(isNumber) && (count == null || values.length === count) ? values.map(v => v.number) : null
const pairs = list => Array.from({ length: list.length / 2 }, (_, i) => [list[2 * i], list[2 * i + 1]])
const colour = number => '#' + number.toString(16).toUpperCase().padStart(6, '0')

function bytes(count) {
  for (const [size, unit] of [[2 ** 20, 'MB'], [2 ** 10, 'KB']])
    if (count >= size) return `${+(count / size).toFixed(2)}\u00A0${unit}`
  return `${count} bytes`
}

// ---- How a fact is shown. Each gets the values, and gives null if they are not what it expects. ----

const plain = values => values.map((value, i) => [i ? ' ' : '',
  isNumber(value) ? code(value.raw) : value === true ? 'Yes' : value === false ? 'No' : value === '' ? '–' : value])
const one = show => values => numbers(values, 1) && show(values[0].number, values[0].raw)
const unit = name => one(n => `${n.toLocaleString('en')}\u00A0${name}`)
const size = one((n, raw) => [bytes(n), ' ', quiet(code(raw))])
const clock = one(n => `${+(n / 1e6).toFixed(3)}\u00A0MHz`)
const milliseconds = one(n => n < 1000 ? `${n}\u00A0ms` : `${+(n / 1000).toFixed(2)}\u00A0s`)
const text = values => values.every(v => typeof v === 'string') ? values.join(', ') : null
const list = values => values.map(v => element('span', { class: 'item' }, isNumber(v) ? code(v.raw) : String(v)))

/** What the converter of the phone measures, 0 to 1023. */
const measured = values => numbers(values) && values.map(({ number }) =>
  element('span', { class: 'measure' }, element('span', { class: 'bar', 'aria-hidden': 'true' },
    element('i', { style: `width: ${Math.min(100, number / 10.23)}%` })), String(number)))

const swatches = values => numbers(values, 2) && values.map(({ number }, i) =>
  element('span', { class: 'item whole' }, element('i', { class: 'swatch', style: `background: ${colour(number)}` }), ['Ground ', 'Dot '][i], code(colour(number))))

const makers = { 0x20: 'ST', 0x89: 'Intel', 0xB0: 'Sharp', 0xEC: 'Samsung' }
const maker = one((n, raw) => [makers[n] ? makers[n] + ' ' : '', makers[n] ? quiet(code(raw)) : code(raw)])

const dot = values => {
  const [width, height] = numbers(values, 2) ?? []
  if (!width || !height) return null
  const scale = 22 / Math.max(width, height)
  return [element('i', { class: 'dot', style: `width: ${width * scale}px; height: ${height * scale}px` }), `${width} : ${height} `, quiet('width to height')]
}

const blocks = values => {
  const all = numbers(values)
  return all && all.length % 2 === 0 ? pairs(all).map(([count, each]) => element('span', { class: 'item' }, `${count} × ${bytes(each)}`)) : null
}

const registers = values => values.length % 2 || !numbers(values) ? null
  : pairs(values).map(([at, to]) => element('span', { class: 'item' }, code(at.raw), ' = ', code(to.raw)))

const keyNames = {
  star: '*', hash: '#', up: 'Up', down: 'Down', left: 'Left', right: 'Right', centre: 'Centre', soft_left: 'Left soft key',
  soft_right: 'Right soft key', call: 'Call', end: 'End', menu: 'Menu', clear: 'C', power: 'Power',
}
const keyName = key => keyNames[key] ?? key

/** The keypad as it is wired: a line for each row, a column for each column. */
function matrix(facts) {
  const [rows, columns] = ['row', 'column'].map(side => facts.get(side + '-lines') ?? facts.get(side + '-pins'))
  const keys = facts.get('keys')
  if (!rows || !columns || !keys || keys.values.length !== rows.values.length * columns.values.length || !text(keys.values)) return null
  const name = value => isNumber(value) ? value.raw : String(value)
  return element('div', { class: 'scroll', tabindex: '0', role: 'group', 'aria-label': 'Wiring of the keypad' }, element('table', { class: 'matrix' },
    element('caption', {}, `${plural(keys.values.filter(k => k !== '').length, 'key')} on ${plural(rows.values.length, 'row')} and ${plural(columns.values.length, 'column')}`),
    element('thead', {}, element('tr', {}, element('td'), columns.values.map(c => element('th', { scope: 'col' }, code(name(c)))))),
    element('tbody', {}, rows.values.map((row, r) => element('tr', {}, element('th', { scope: 'row' }, code(name(row))),
      columns.values.map((_, c) => {
        const key = keys.values[c * rows.values.length + r]
        return element('td', {}, key ? element('span', { class: 'key' }, keyName(key)) : quiet('–'))
      }))))))
}

/** How much quieter the buzzer is at each pitch than at its loudest. */
function response(facts) {
  const all = numbers(facts.get('response')?.values ?? [])
  if (!all?.length || all.length % 2 || all.length < 4) return null
  const points = pairs(all)
  const [low, high] = [points[0][0], points.at(-1)[0]]
  if (!low || points.some(([hz], i) => i && hz <= points[i - 1][0])) return null
  const deepest = Math.max(10, Math.ceil(Math.max(...points.map(p => p[1])) / 10) * 10)
  const [left, top, width, height] = [52, 14, 536, 170]
  const x = hz => left + width * Math.log(hz / low) / Math.log(high / low), y = db => top + height * db / deepest
  const line = points.map(([hz, db], i) => `${i ? 'L' : 'M'}${x(hz).toFixed(1)} ${y(db).toFixed(1)}`).join('')
  const steps = [100, 200, 500, 1000, 2000, 5000, 10000, 20000].filter(hz => hz >= low && hz <= high)
  const step = deepest > 40 ? 20 : 10
  const loudest = points.filter(p => p[1] === 0).map(p => p[0])
  return element('figure', {},
    element('svg', { viewBox: '0 0 600 216', role: 'img', 'aria-label': `Loudness from ${low} to ${high} Hz. ${loudest.length ? `Loudest at ${loudest.join(', ')} Hz.` : ''} The numbers are in the table below.` },
      steps.map(hz => element('g', {}, element('line', { x1: x(hz), x2: x(hz), y1: top, y2: top + height, class: 'grid' }),
        element('text', { x: x(hz), y: top + height + 22, 'text-anchor': 'middle' }, hz >= 1000 ? `${hz / 1000}k` : String(hz)))),
      Array.from({ length: Math.floor(deepest / step) + 1 }, (_, i) => i * step).map(db => element('g', {},
        element('line', { x1: left, x2: left + width, y1: y(db), y2: y(db), class: 'grid' }),
        element('text', { x: left - 8, y: y(db) + 5, 'text-anchor': 'end' }, db ? `−${db}` : '0'))),
      element('path', { d: `${line}L${x(high)} ${top + height}L${left} ${top + height}Z`, class: 'area' }),
      element('path', { d: line, class: 'curve' })),
    element('figcaption', {}, 'Loudness in dB below the loudest note, by pitch in Hz'),
    element('details', {}, element('summary', {}, 'The numbers'), element('p', { class: 'numbers' },
      points.map(([hz, db]) => element('span', { class: 'item' }, `${hz}\u00A0Hz `, quiet(db ? `−${db}\u00A0dB` : '0\u00A0dB'))))))
}

/** Where the settings are in the flash chip. */
function flashMap(facts, phone) {
  const [total, start, journal] = [[phone.parts.find(p => p.kind === 'nor-flash')?.facts, 'size'], [facts, 'offset'], [facts, 'journal-offset']]
    .map(([from, name]) => numbers(from?.get(name)?.values ?? [], 1)?.[0])
  if (!total || !(start < total) || !(journal == null || (journal >= start && journal < total))) return null
  const share = (from, to) => `flex-grow: ${(to - from) / total}`
  return element('figure', {}, element('div', { class: 'map', 'aria-hidden': 'true' },
    element('i', { style: share(0, start) }), element('i', { class: 'settings', style: share(start, journal ?? total) }),
    journal != null && element('i', { class: 'journal', style: share(journal, total) })),
  element('figcaption', {}, `The flash chip: software ${bytes(start)}, settings ${bytes((journal ?? total) - start)}${journal != null ? `, their journal and the rest ${bytes(total - journal)}` : ''}`))
}

/** Width and height in one line. */
const dots = facts => {
  const [width, height] = ['width', 'height'].map(name => numbers(facts.get(name)?.values ?? [], 1)?.[0])
  return width && height ? { width, height } : null
}

// ---- The kinds of parts, in the order of the page. A fact has a label and how it is shown. ----

const id = 'Device ID', irq = ['Interrupt pin', plain], address = ['Address on I²C', plain], powerKey = ['Key on this chip', values => text(values.map(keyName))]
const kinds = {
  lcd: { group: 'Display', title: 'Display', facts: {
    controller: ['Controller', plain], 'pixel-shape': ['Shape of a dot', dot],
    border: ['Empty border', values => numbers(values, 2) && `${values[0].number} dots at the sides, ${values[1].number} above and below`],
    'colours-unlit': ['Colours, light off', swatches], 'colours-lit': ['Colours, light on', swatches],
    'panel-id': ['Panel ID', plain], 'byte-time-ns': ['Time for a byte', unit('ns')], 'tearing-pin': ['Pin for a new picture', plain] } },
  keypad: { group: 'Keys', title: 'Keypad', draw: matrix, drawn: ['keys'], facts: {
    'row-lines': ['Row lines', plain], 'column-lines': ['Column lines', plain], 'row-pins': ['Row pins', plain], 'column-pins': ['Column pins', plain],
    keys: ['Keys', values => list(values.filter(v => v !== '').map(v => typeof v === 'string' ? keyName(v) : v))] } },
  soc: { group: 'Processor and memory', title: 'Main chip', facts: {
    version: ['Version', plain], 'dsp-reset-ready': ['DSP ready after reset, mask', plain], 'dsp-ping-pong': ['DSP loads in two buffers in turn', plain] } },
  cpu: { group: 'Processor and memory', title: 'Processor', facts: { 'clock-hz': ['Clock', clock] } },
  sram: { group: 'Processor and memory', title: 'Memory', facts: { size: ['Size', size] } },
  sdram: { group: 'Processor and memory', title: 'Memory', facts: { size: ['Size', size], base: ['Starts at', plain] } },
  'nor-flash': { group: 'Processor and memory', title: 'Flash', facts: {
    size: ['Size', size], 'manufacturer-id': ['Maker', maker], 'device-id': [id, plain], 'erase-blocks': ['Erase blocks', blocks],
    'erase-block-size': ['Erase block', size], 'command-set': ['Command set', plain] } },
  settings: { group: 'Processor and memory', title: 'Settings in the flash', draw: flashMap, facts: {
    offset: ['Start at', plain], 'journal-offset': ['Their journal starts at', plain], 'eeprom-size': ['Size', size] } },
  battery: { group: 'Power', title: 'Battery', note: 'What the phone’s converter reads, from 0 to 1023', facts: {
    'voltage-adc': ['Voltage', measured], 'lower-voltage-adc': ['Voltage, from one bar up', measured], 'type-adc': ['Type', measured],
    'temperature-adc': ['Temperature', measured] } },
  ccont: { group: 'Power', title: 'Power chip CCONT', facts: {
    'power-key': powerKey, 'battery-voltage-channel': ['Channel for the voltage', plain],
    'battery-type-channel': ['Channel for the battery type', plain], 'battery-temperature-channel': ['Channel for the temperature', plain] } },
  avilma: { group: 'Power', title: 'Power and sound chip AVILMA', facts: { 'chip-id': ['Chip ID', plain], 'irq-pin': irq, 'power-key': powerKey } },
  betty: { group: 'Power', title: 'Energy chip BETTY', facts: { 'chip-id': ['Chip ID', plain], 'irq-pin': irq } },
  buzzer: { group: 'Sound and vibration', title: 'Buzzer', draw: response, drawn: ['response'], facts: { response: ['Loudness by pitch', plain] } },
  headset: { group: 'Sound and vibration', title: 'Headset', facts: {} },
  'fm-radio': { group: 'Sound and vibration', title: 'FM radio', facts: { address, 'irq-pin': irq } },
  vibra: { group: 'Sound and vibration', title: 'Vibration motor', facts: {} },
  camera: { group: 'Camera and connections', title: 'Camera', facts: { address } },
  bcm2048: { group: 'Camera and connections', title: 'Bluetooth chip BCM2048', facts: {
    'manufacturer-id': ['Maker ID', plain], 'version-id': ['Version ID', plain], 'reset-pin': ['Reset pin', plain],
    'host-wake-pin': ['Pin that wakes the phone', plain], 'cts-pin': ['Clear-to-send pin', plain] } },
  usb: { group: 'Camera and connections', title: 'USB', facts: {} },
  'card-slot': { group: 'Camera and connections', title: 'Memory card slot', facts: { 'detect-pin': ['Pin that says a card is in', plain] } },
  'i2c-chip': { group: 'More chips', title: 'Chip on I²C', facts: { address, 'reset-values': ['Registers after reset', registers] } },
  firmware: { group: 'Firmware', title: 'Firmware', facts: {
    'program-va': ['Program runs at', plain], 'started-after-ms': ['First screen by', milliseconds], 'fake-sim': ['Has a SIM card of its own', plain],
    'hardware-version': ['Hardware version in the flash', plain], 'synthetic-drm-key': ['Nemu makes up a DRM key', plain] } },
}
const OTHER = 'Other parts'

// ---- The page ----

const marks = { H: 'Two sources or more', M: 'One source', I: 'Inferred, or a guess' }
const mark = tag => tag && element('span', { class: `mark ${tag}`, role: 'img', 'aria-label': marks[tag], title: marks[tag] })

/** The rows of a part: those that this page knows in its own order, then the others as the file has them. */
function rows(part, kind, hidden) {
  const facts = new Map(part.facts), all = []
  const both = kind.group && dots(facts)
  if (both) {
    const tag = ['I', 'M', 'H'].find(t => t === facts.get('width').evidence || t === facts.get('height').evidence)
    const million = both.width * both.height / 1e6
    all.push(['Size', [`${both.width} × ${both.height} dots`, million >= 1 ? quiet(` ${million.toFixed(1)} megapixels`) : ''], tag])
    facts.delete('width')
    facts.delete('height')
  }
  for (const [name, [label, show]] of Object.entries(kind.facts)) {
    const fact = facts.get(name)
    facts.delete(name)
    if (fact && !hidden.includes(name)) all.push([label, show(fact.values) ?? plain(fact.values), fact.evidence])
  }
  for (const [name, fact] of facts) all.push([code(name), plain(fact.values), fact.evidence])
  return all
}

function section(part, phone) {
  const kind = kinds[part.kind] ?? { title: part.kind, facts: {} }
  const picture = kind.draw?.(part.facts, phone)
  const facts = rows(part, kind, picture ? kind.drawn ?? [] : [])
  // What is in the picture needs its mark, too.
  const seen = picture && kind.drawn ? part.facts.get(kind.drawn[0]).evidence : facts.length ? null : part.evidence
  return element('section', { class: 'part' },
    element('div', { class: 'title' },
      // Where the group has the same name, only screen readers need it twice.
      element('h3', { class: kind.title === kind.group && !seen && part.id === part.kind ? 'hidden' : null },
        kinds[part.kind] ? kind.title : code(part.kind), part.id !== part.kind ? [' ', code(part.id)] : null, seen ? [' ', mark(seen)] : null),
      kind.note ? element('p', { class: 'note' }, kind.note) : null),
    element('div', {}, picture,
      facts.length ? element('table', { class: 'facts' }, element('tbody', {}, facts.map(([label, value, tag]) =>
        element('tr', {}, element('th', { scope: 'row' }, label), element('td', {}, value), element('td', {}, mark(tag)))))) : null,
      !facts.length && !picture ? element('p', { class: 'quiet' }, 'The phone has it. The file says no more.') : null))
}

const keysOf = phone => {
  const all = phone.parts.flatMap(p => [...(p.kind === 'keypad' ? p.facts.get('keys')?.values ?? [] : []), ...(p.facts.get('power-key')?.values ?? [])])
  return [...new Set(all.filter(key => typeof key === 'string' && key))]
}

/** Width to height of the display with its border. */
function displayShape(phone) {
  const facts = phone.parts.find(p => p.kind === 'lcd')?.facts, size = facts && dots(facts)
  if (!size) return null
  const two = (name, otherwise) => { const n = numbers(facts.get(name)?.values ?? [], 2); return n?.every(v => v >= (name === 'border' ? 0 : 1)) ? n : otherwise }
  const [width, height] = two('pixel-shape', [1, 1]), [sides, ends] = two('border', [0, 0])
  return (size.width + 2 * sides) * width / ((size.height + 2 * ends) * height)
}

/** Nemu's skin of this model, if its keys and its display are those of the file. */
async function skin(phone) {
  const name = phone.code.toLowerCase().replaceAll('-', '')
  if (!page.dataset.skins.split(' ').includes(name)) return null
  const address = `../phones/${name}.svg`, answer = await fetch(address)
  if (!answer.ok) return null
  const drawing = new DOMParser().parseFromString(await answer.text(), 'image/svg+xml')
  const screen = drawing.getElementById('screen'), shape = displayShape(phone)
  if (!screen || !shape || Math.abs(shape * screen.getAttribute('height') / screen.getAttribute('width') - 1) > .05) return null
  if (keysOf(phone).some(key => !drawing.getElementById(`key_${key}`))) return null
  return element('img', { src: address, alt: `Front of the ${phone.name}` })
}

/** A front from the file alone: the display in its proportions, and the keys that it names in their usual order. */
function front(phone) {
  const keys = keysOf(phone), shape = displayShape(phone), parts = []
  const usual = [['soft_left', 'up', 'soft_right'], ['left', 'centre', 'right'], ['clear', 'menu', null], ['call', 'down', 'end'],
    ['1', '2', '3'], ['4', '5', '6'], ['7', '8', '9'], ['star', '0', 'hash']]
  const others = keys.filter(key => key !== 'power' && !usual.flat().includes(key))
  for (let i = 0; i < others.length; i += 3) usual.push(others.slice(i, i + 3))
  let y = 34
  if (shape) {
    const width = Math.min(196, 250 * shape), height = width / shape
    const unlit = numbers(phone.parts.find(p => p.kind === 'lcd').facts.get('colours-unlit')?.values ?? [], 2)
    parts.push(element('rect', { x: 120 - width / 2, y, width, height, rx: 4, fill: unlit ? colour(unlit[0]) : '#17191f', class: 'glass' }))
    y += height + 24
  }
  for (const row of usual.filter(row => row.some(key => keys.includes(key)))) {
    row.forEach((key, i) => keys.includes(key) && parts.push(element('rect', { x: 22 + i * 68, y, width: 60, height: 30, rx: 15, class: 'button' }),
      element('text', { x: 52 + i * 68, y: y + 20, 'text-anchor': 'middle' }, { soft_left: '–', soft_right: '–', up: '▲', down: '▼', left: '◀', right: '▶', centre: '●' }[key] ?? keyName(key).slice(0, 7))))
    y += 40
  }
  if (keys.includes('power')) parts.unshift(element('rect', { x: 95, y: 2, width: 50, height: 14, rx: 6, class: 'button' }))
  y = Math.max(y + 14, 120)
  return element('svg', { viewBox: `0 0 240 ${y + 4}`, role: 'img', 'aria-label': `A plain front with ${shape ? 'the display and ' : ''}${plural(keys.length, 'key')}`, class: 'front' },
    element('rect', { x: 3, y: 10, width: 234, height: y - 10, rx: 34, class: 'shell' }), parts)
}

function summary(phone) {
  const find = (kinds, name) => numbers(phone.parts.find(p => kinds.includes(p.kind))?.facts.get(name)?.values ?? [], 1)?.[0]
  const lcd = phone.parts.find(p => p.kind === 'lcd'), size = lcd && dots(lcd.facts), keys = keysOf(phone).length
  const [hertz, memory, flash] = [find(['cpu'], 'clock-hz'), find(['sram', 'sdram'], 'size'), find(['nor-flash'], 'size')]
  return element('dl', { class: 'summary' }, [['Model', phone.code], ['Family', phone.family], ['Display', size && `${size.width} × ${size.height}`], ['Processor', hertz && `${+(hertz / 1e6).toFixed(1)} MHz`],
    ['Memory', memory && bytes(memory)], ['Flash', flash && bytes(flash)], ['Keys', keys || null]].filter(([, value]) => value)
    .map(([label, value]) => element('div', {}, element('dt', {}, label), element('dd', {}, String(value)))))
}

/** The parts and facts that this page has no words for. */
function unknown(phone) {
  return phone.parts.flatMap(part => {
    const kind = kinds[part.kind]
    if (!kind) return [part.id]
    return [...part.facts.keys()].filter(name => !(name in kind.facts) && !(['lcd', 'camera'].includes(part.kind) && ['width', 'height'].includes(name))).map(name => `${name} in ${part.id}`)
  })
}

const page = document.getElementById('phone'), message = document.getElementById('message')
let latest = 0

async function show(source, own) {
  const phone = readPhone(source), turn = ++latest
  const known = await skin(phone).catch(() => null)
  if (turn !== latest) return
  document.title = `${phone.name}, specs - Nemu`
  document.getElementById('name').textContent = phone.name
  message.replaceChildren()
  const strange = unknown(phone)
  if (own) message.append(element('p', {}, `This is your file ${own}. It stays on your device.`,
    strange.length ? ` Nemu does not know ${strange.join(', ')}: shown under the name in the file.` : ''))
  const groups = [...new Set(Object.values(kinds).map(kind => kind.group)), OTHER]
  const order = Object.keys(kinds)
  const parts = [...phone.parts].sort((a, b) => order.indexOf(a.kind) - order.indexOf(b.kind))
  page.replaceChildren(
    element('aside', { 'aria-label': 'Overview' }, element('figure', { class: 'preview' }, known ?? front(phone),
      element('figcaption', {}, known ? 'Nemu’s skin for it' : 'Drawn from the file: its display and its keys. The real phone looks different.')), summary(phone)),
    element('div', { class: 'groups' },
      element('p', { class: 'legend' }, Object.entries(marks).map(([tag, words]) => element('span', {}, element('span', { class: `mark ${tag}`, 'aria-hidden': 'true' }), ' ', words))),
      groups.map(group => {
        const inside = parts.filter(part => (kinds[part.kind]?.group ?? OTHER) === group)
        const links = group === 'Firmware' ? phone.links : []
        return inside.length || links.length ? element('section', { class: 'group' }, element('h2', {}, group), inside.map(part => section(part, phone)),
          links.length ? element('section', { class: 'part' }, element('h3', {}, 'Where to get it'), element('ul', { class: 'links' }, links.map(link =>
            element('li', {}, element('a', { href: link.address, rel: 'noreferrer nofollow' }, link.label), ' ', quiet(link.host))))) : null) : null
      }),
      element('details', { class: 'source' }, element('summary', {}, 'The file, with its comments'), element('pre', { tabindex: '0' }, element('code', {}, source)))))
  page.hidden = false
}

function complain(title, error, source) {
  latest++
  const line = error instanceof Mistake ? source.split('\n')[error.line - 1]?.trim().slice(0, 120) : null
  message.replaceChildren(element('div', { class: 'mistake', role: 'alert' }, element('h2', {}, title),
    element('p', {}, error instanceof Mistake ? `Line ${error.line}: ${error.message}.` : error.message), line ? element('pre', {}, element('code', {}, line)) : null))
  message.scrollIntoView({ block: 'nearest' })
}

async function open(file) {
  let source = ''
  try {
    if (file.size > 256 * 1024) throw new Mistake(1, 'the file is longer than 256 KB')
    source = await file.text()
    await show(source, file.name)
    choose(null)
  } catch (error) {
    complain(`${file.name} cannot be shown`, error, source)
  }
}

const links = [...document.querySelectorAll('#phones a')]
const nameIn = address => new URL(address, location.href).searchParams.get('phone')
const choose = name => {
  for (const link of links) nameIn(link.href) === name ? link.setAttribute('aria-current', 'page') : link.removeAttribute('aria-current')
}

async function go() {
  const name = nameIn(location.href) ?? nameIn(links[0].href)
  if (!links.some(link => nameIn(link.href) === name)) {
    choose(null)
    return complain('There is no such phone', new Error('Choose one from the list, or open a file.'), '')
  }
  choose(name)
  try {
    const answer = await fetch(`models/${name}.kdl`)
    if (!answer.ok) throw new Error('The file could not be loaded.')
    const source = await answer.text()
    if (name === (nameIn(location.href) ?? nameIn(links[0].href))) await show(source)
  } catch (error) {
    complain('This phone cannot be shown', error, '')
  }
}

for (const link of links) link.addEventListener('click', event => {
  if (event.ctrlKey || event.metaKey || event.shiftKey || event.altKey) return
  event.preventDefault()
  history.pushState(null, '', link.href)
  go()
})
addEventListener('popstate', go)

const input = document.getElementById('file')
input.addEventListener('change', () => {
  if (input.files[0]) open(input.files[0])
  input.value = '' // so that the same file can be opened again after a change
})
addEventListener('dragover', event => {
  if (!event.dataTransfer.types.includes('Files')) return
  event.preventDefault()
  document.body.classList.add('drop')
})
addEventListener('dragleave', event => { if (!event.relatedTarget) document.body.classList.remove('drop') })
addEventListener('drop', event => {
  document.body.classList.remove('drop')
  if (!event.dataTransfer.files.length) return
  event.preventDefault()
  open(event.dataTransfer.files[0])
})

go()
