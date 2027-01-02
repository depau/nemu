// The specs of a phone, made from its KDL file and from what follows from it, see known.js. The words here are for kinds of
// parts and facts, never for a single phone. What this page does not know, it shows under the name that it has in the file.
import { Mistake, readPhone } from './kdl.js'
import { bluetoothChips, controllers, families, flashChips, flashMakers, i2cChips } from './known.js'
import { paint } from './source.js'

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
  return `${count} byte${count === 1 ? '' : 's'}`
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

/** Pins of the main chip; what they are in its registers depends on the family. */
const gpio = (values, phone) => numbers(values) && values.map(pin => {
  const where = families[phone.family]?.gpio?.(pin.number)
  return element('span', { class: 'item' }, code(pin.raw), where && quiet(` ${where}`))
})

const swatches = values => numbers(values, 2) && values.map(({ number }, i) =>
  element('span', { class: 'item whole' }, element('i', { class: 'swatch', style: `background: ${colour(number)}` }), ['Background ', 'Pixel '][i], code(colour(number))))

const maker = one((n, raw) => [flashMakers[n] ? flashMakers[n] + ' ' : '', flashMakers[n] ? quiet(code(raw)) : code(raw)])

const dot = values => {
  const [width, height] = numbers(values, 2) ?? []
  if (!width || !height) return null
  const scale = 22 / Math.max(width, height)
  return [element('i', { class: 'dot', style: `width: ${width * scale}px; height: ${height * scale}px` }), `${width}:${height}`]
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
  volume_up: 'Volume up', volume_down: 'Volume down', rewind: 'Music back', play: 'Play', forward: 'Music forward',
}
const keyName = key => keyNames[key] ?? key

/** The keypad as it is wired: a line for each row, a column for each column. */
function matrix(facts) {
  const [rows, columns] = ['row', 'column'].map(side => facts.get(side + '-lines') ?? facts.get(side + '-pins'))
  const keys = facts.get('keys')
  if (!rows || !columns || !keys || keys.values.length !== rows.values.length * columns.values.length || !text(keys.values)) return null
  const name = value => isNumber(value) ? value.raw : String(value)
  return element('div', { class: 'scroll', tabindex: '0', role: 'group', 'aria-label': 'Key matrix' }, element('table', { class: 'matrix' },
    element('caption', {}, `${plural(keys.values.filter(k => k !== '').length, 'key')}, ${rows.values.length} × ${columns.values.length} matrix`),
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
    element('svg', { viewBox: '0 0 600 216', role: 'img', 'aria-label': `Frequency response from ${low} to ${high} Hz. ${loudest.length ? `Peak at ${loudest.join(', ')} Hz.` : ''} The values are in the list below.` },
      steps.map(hz => element('g', {}, element('line', { x1: x(hz), x2: x(hz), y1: top, y2: top + height, class: 'grid' }),
        element('text', { x: x(hz), y: top + height + 22, 'text-anchor': 'middle' }, hz >= 1000 ? `${hz / 1000}k` : String(hz)))),
      Array.from({ length: Math.floor(deepest / step) + 1 }, (_, i) => i * step).map(db => element('g', {},
        element('line', { x1: left, x2: left + width, y1: y(db), y2: y(db), class: 'grid' }),
        element('text', { x: left - 8, y: y(db) + 5, 'text-anchor': 'end' }, db ? `−${db}` : '0'))),
      element('path', { d: `${line}L${x(high)} ${top + height}L${left} ${top + height}Z`, class: 'area' }),
      element('path', { d: line, class: 'curve' })),
    element('figcaption', {}, 'Output level in dB relative to the peak, by frequency in Hz'),
    element('details', {}, element('summary', {}, 'Values'), element('p', { class: 'numbers' },
      points.map(([hz, db]) => element('span', { class: 'item' }, `${hz}\u00A0Hz `, quiet(db ? `−${db}\u00A0dB` : '0\u00A0dB'))))))
}

// ---- Address charts: one tooltip for mouse, keyboard and touch ----

const ADDRESS_SPACE = 2 ** 32
const hex = n => `0x${n.toString(16).toUpperCase().padStart(8, '0')}`
const numberFact = (facts, name) => numbers(facts?.get(name)?.values ?? [], 1)?.[0]
const weakest = tags => tags.includes('I') ? 'I' : tags.includes('M') ? 'M' : tags.every(tag => tag === 'H') ? 'H' : null
const amount = n => n >= 1024 ? `${bytes(n)} (${n.toLocaleString('en')} bytes)` : bytes(n)
const percent = (size, total) => {
  const share = 100 * size / total
  return share > 0 && share < .1 ? 'under 0.1 %' : `${share.toLocaleString('en', { maximumFractionDigits: 1 })} %`
}
const range = region => region.size == null ? `${hex(region.start)}; end not known` : `${hex(region.start)}–${hex(region.start + region.size - 1)}`
const regionWords = (region, total) => `${region.name}. ${region.space ? `${region.space} addresses. ` : ''}${range(region)}. ${
  region.size == null ? 'Size not known.' : `${amount(region.size)}.`}${total !== ADDRESS_SPACE && region.size != null
  ? ` ${percent(region.size, total)} of the chip.` : ''}${region.overlap ? ' Overlapping ranges.' : ''}${region.note ? ` ${region.note}` : ''}`
const sourceLink = ([path, label]) => element('a', { href: `https://github.com/depau/nemu/blob/main/${path}` }, label)

const mapTip = element('div', { id: 'map-tip', role: 'tooltip', hidden: '' })
document.body.append(mapTip)
let tipTarget = null, tipPinned = false, tipTimer, tipX = null // where the mouse came in
function closeTip() {
  clearTimeout(tipTimer)
  tipTarget?.removeAttribute('aria-describedby')
  tipTarget = null
  tipPinned = false
  mapTip.hidden = true
}
function placeTip() {
  if (!tipTarget) return
  const box = tipTarget.getBoundingClientRect()
  if (!tipTarget.isConnected || box.bottom < 0 || box.top > innerHeight) return closeTip()
  const width = mapTip.offsetWidth, height = mapTip.offsetHeight
  const left = Math.max(8, Math.min((tipX ?? box.left + box.width / 2) - width / 2, innerWidth - width - 8))
  // It overlaps the button, so that the mouse gets to its links without crossing another area.
  const below = box.bottom - 6
  const top = below + height <= innerHeight - 8 ? below : Math.max(8, box.top - height + 6)
  mapTip.style.left = `${left}px`
  mapTip.style.top = `${top}px`
}
function openTip(button, region, total, pinned = false, x = null) {
  clearTimeout(tipTimer)
  tipX = x
  tipTarget?.removeAttribute('aria-describedby')
  tipTarget = button
  tipPinned = pinned
  const lines = [...new Set(region.lines)]
  const row = (label, value) => [element('dt', {}, label), element('dd', {}, value)]
  mapTip.replaceChildren(...[
    element('h4', { class: 'map-tip-title' }, region.name),
    element('dl', {},
      row(region.space ? `${region.space} range` : 'Range', code(range(region))),
      row('Size', region.size == null ? 'Not known' : amount(region.size)),
      total !== ADDRESS_SPACE && region.size != null ? row('Share', percent(region.size, total)) : null),
    region.overlap ? element('p', { class: 'map-tip-note' }, 'Overlapping ranges; priority is not known.') : null,
    region.note ? element('p', { class: 'map-tip-note' }, region.note) : null,
    region.context ? element('p', { class: 'map-tip-note' }, region.context) : null,
    region.source || lines.length ? element('p', { class: 'map-tip-sources' },
      region.source ? sourceLink(region.source) : null,
      lines.map(line => [' ', element('a', { href: `#L${line}` }, `File line ${line}`)])) : null].filter(Boolean))
  // Keep the shared popup beside its button in the tab order, so its sources are reachable.
  button.after(mapTip)
  mapTip.hidden = false
  button.setAttribute('aria-describedby', 'map-tip')
  placeTip()
}
function leaveTip() {
  clearTimeout(tipTimer)
  tipTimer = setTimeout(() => {
    if (!tipPinned && document.activeElement !== tipTarget && !mapTip.contains(document.activeElement) && !mapTip.matches(':hover')) closeTip()
  }, 200)
}
mapTip.addEventListener('pointerenter', () => clearTimeout(tipTimer))
mapTip.addEventListener('pointerleave', leaveTip)
mapTip.addEventListener('focusout', event => {
  if (!mapTip.contains(event.relatedTarget) && event.relatedTarget !== tipTarget) closeTip()
})
document.addEventListener('keydown', event => {
  if (event.key !== 'Escape') return
  if (mapTip.contains(document.activeElement)) tipTarget?.focus()
  closeTip()
})
document.addEventListener('click', event => {
  if (tipTarget && !tipTarget.contains(event.target) && !mapTip.contains(event.target)) closeTip()
})
addEventListener('resize', placeTip)
addEventListener('scroll', placeTip, { capture: true, passive: true })

function regionButton(region, total, attributes, ...children) {
  const words = regionWords(region, total)
  // The full label remains available even when touch is used with a screen reader.
  const button = element('button', { type: 'button', 'aria-label': words, ...attributes }, ...children)
  button.addEventListener('pointerenter', event => {
    if (event.pointerType !== 'mouse' || tipPinned) return
    clearTimeout(tipTimer)
    if (tipTarget === button) return
    // An open one stays for a moment, as the mouse may be on its way to it.
    tipTimer = setTimeout(() => openTip(button, region, total, false, event.clientX), tipTarget ? 200 : 0)
  })
  button.addEventListener('pointerleave', leaveTip)
  button.addEventListener('focus', () => openTip(button, region, total))
  button.addEventListener('blur', event => {
    if (tipTarget === button && !mapTip.contains(event.relatedTarget)) closeTip()
  })
  button.addEventListener('click', () => {
    if (tipTarget === button && tipPinned) closeTip()
    else openTip(button, region, total, true, tipTarget === button ? tipX : null)
  })
  return button
}

/** Areas bounded by the file's offsets, not a guessed firmware partition table. */
function flashMap(facts, phone) {
  const total = numberFact(facts, 'size')
  if (!(total > 0 && total <= ADDRESS_SPACE)) return null
  const settings = phone.parts.filter(p => p.kind === 'settings')
  const offsets = settings.length === 1 ? settings[0].facts : null
  const start = numberFact(offsets, 'offset'), journal = numberFact(offsets, 'journal-offset')
  const valid = start != null && start < total && (!offsets.has('journal-offset') || (journal >= start && journal < total))
  if (!valid) return null
  const regions = [
    { name: 'Before settings', start: 0, size: start },
    { name: 'EEPROM area', label: 'EEPROM', start, size: (journal ?? total) - start, kind: 'settings' },
    journal != null && { name: 'Journal to end of chip', label: 'Journal', start: journal, size: total - journal, kind: 'journal' },
  ].filter(region => region && region.size > 0)
  const lines = [facts.get('size').line, offsets.get('offset').line, ...offsets.has('journal-offset') ? [offsets.get('journal-offset').line] : []]
  return element('figure', { class: 'flash-map' },
    element('div', { class: 'map', 'aria-label': 'Flash map' }, regions.map(region =>
      regionButton({ ...region, lines }, total, { class: region.kind, style: `flex-grow: ${region.size / total}` }, region.label ?? region.name))),
    element('figcaption', {}, 'Flash map · Not to scale ', derived('Calculated from the flash size and settings offsets in the KDL file.')))
}

/** A sparse CPU map: gaps mean unknown, never unused. Chip extents come only from the file. */
function memoryMap(phone) {
  const known = families[phone.family]?.memory
  if (!known) return element('section', { class: 'group memory', id: 'memory' }, element('h2', {}, 'Memory map'),
    element('p', { class: 'note' }, 'Not known'))
  const physical = [], virtual = [], notes = []
  const add = (into, region) => {
    if (!Number.isInteger(region.start) || region.start < 0 || region.start >= ADDRESS_SPACE ||
        (region.size != null && (!Number.isInteger(region.size) || region.size <= 0 || region.start + region.size > ADDRESS_SPACE))) {
      notes.push(`${region.name}: this extent cannot be placed in a 32-bit address space.`)
      return
    }
    into.push(region)
  }
  for (const [start, size, name, evidence, note, source = known.source] of known.fixed)
    add(physical, { start, size, name, evidence, note, source })
  for (const part of phone.parts) {
    if (!['nor-flash', 'sram', 'sdram'].includes(part.kind)) continue
    const sizeFact = part.facts.get('size'), size = numberFact(part.facts, 'size')
    const baseFact = part.facts.get('base')
    const where = part.kind === 'nor-flash' ? known.flash : part.kind === 'sram' ? known.sram : null
    const start = where?.base ?? (part.kind === 'sdram' ? numberFact(part.facts, 'base') : null)
    const name = `${kinds[part.kind].title}${part.id === part.kind ? '' : ` (${part.id})`}`
    if (start == null || size == null || size === 0) {
      notes.push(`${name}: ${start == null ? 'base address' : 'size'} not known or not usable in this file.`)
      continue
    }
    const source = where?.source ?? known.source
    const evidence = weakest([sizeFact.evidence, where?.evidence ?? baseFact?.evidence])
    const region = { start, size, name, evidence, source, lines: [sizeFact.line, ...baseFact ? [baseFact.line] : []],
      note: where?.note ?? (part.kind === 'sdram' && baseFact?.evidence === 'I'
        ? 'Base address is inferred or a placeholder in the KDL file, not verified on the hardware.'
        : 'Chip size from the KDL file; base from the file or the family address table.') }
    if (where?.window && size > where.window) {
      notes.push(`${name}: chip size exceeds the family’s ${bytes(where.window)} flash window; mapping not known.`)
    } else {
      add(physical, region)
      // Only the 2 MB mirror is established by the hardware sources; odd chip sizes do not
      // justify copying Nemu's modulo-address decoding as a new claim about the hardware.
      if (part.kind === 'nor-flash' && where?.window && size === 0x200000)
        add(physical, { ...region, start: start + size, name: 'NOR flash mirror',
          note: 'Second mapping of the same chip, not extra flash capacity.' })
    }
    if (part.kind === 'nor-flash' && known.virtualFlash)
      add(virtual, { ...region, start: known.virtualFlash.base, name: 'NOR virtual window',
        evidence: weakest([sizeFact.evidence, known.virtualFlash.evidence]),
        source: known.virtualFlash.source, note: known.virtualFlash.note })
  }
  if (!phone.parts.some(p => p.kind === 'nor-flash')) notes.push('NOR flash size: not known.')
  if (!phone.parts.some(p => ['sram', 'sdram'].includes(p.kind))) notes.push('External RAM size and extent: not known.')
  const program = phone.parts.find(p => p.kind === 'firmware')?.facts.get('program-va')
  if (known.virtualFlash && program) {
    const start = numbers(program.values, 1)?.[0]
    if (start != null) add(virtual, { start, size: null, name: 'Program link address', evidence: program.evidence, lines: [program.line],
      note: 'Virtual start from program-va. Program length, flash offset and physical translation are not given in the KDL file.' })
  }
  for (const [start, size, name, evidence, note, source] of known.landmarks ?? [])
    add(virtual, { start, size, name, evidence, note, source })
  const withGaps = regions => {
    regions.sort((a, b) => a.start - b.start)
    let cursor = 0, furthest = null
    const rows = []
    const gap = end => rows.push({ start: cursor, size: end - cursor, name: 'Not known', kind: 'unknown',
      note: 'Unlisted addresses are not known here, not necessarily unused.' })
    for (const region of regions) {
      if (region.start > cursor) gap(region.start)
      if (region.size != null && region.start < cursor) {
        region.overlap = true
        if (furthest) furthest.overlap = true
      }
      rows.push(region)
      if (region.size == null) cursor = Math.max(cursor, region.start)
      else if (region.start + region.size > cursor) {
        cursor = region.start + region.size
        furthest = region
      }
    }
    if (cursor < ADDRESS_SPACE) gap(ADDRESS_SPACE)
    return rows
  }
  const column = (regions, space) => {
    const rows = withGaps(regions), context = notes.join(' ')
    const row = region => {
      const height = region.kind === 'unknown' ? 28 : 44 + Math.round(4 * Math.log2(1 + (region.size ?? 0) / 256))
      return element('li', { class: `memory-region ${region.kind ?? ''}${region.size == null ? ' landmark' : ''}${region.overlap ? ' overlap' : ''}` },
        element('span', { class: 'region-address', 'aria-hidden': 'true' }, hex(region.start)),
        regionButton({ ...region, space, context }, ADDRESS_SPACE, { class: 'region-bar', style: `min-height: ${height}px` },
          element('strong', {}, region.name),
          region.kind === 'unknown' ? null : element('span', { class: 'region-size' }, region.size == null ? 'Size not known' : bytes(region.size))),
        region.kind === 'unknown' ? null : element('span', { class: 'memory-flags' },
          element('span', { class: 'evidence' }, derived('Derived from the KDL file and the sourced family table.'), mark(region.evidence)),
          region.overlap ? element('span', { class: 'overlap-flag', role: 'img', 'aria-label': 'Overlapping ranges' }, '!') : null,
          [...new Set(region.lines)].map(line => element('span', { class: 'at' }, lineLink(line)))))
    }
    return element('div', { class: 'memory-column' }, element('h3', {}, space),
      element('ol', { class: 'memory-regions', 'aria-label': `${space} memory map` }, rows.map(row)),
      element('span', { class: 'region-end', 'aria-hidden': 'true' }, hex(ADDRESS_SPACE - 1)))
  }
  return element('section', { class: 'group memory', id: 'memory' },
    element('h2', {}, 'Memory map'),
    element('figure', { class: 'memory-drawing' },
      element('div', { class: 'memory-columns' }, column(physical, 'Physical'), virtual.length ? column(virtual, 'Virtual') : null),
      element('figcaption', {}, 'Not to scale')))
}

/** Width and height in one line. */
const dots = facts => {
  const [width, height] = ['width', 'height'].map(name => numbers(facts.get(name)?.values ?? [], 1)?.[0])
  return width && height ? { width, height } : null
}

/** What the emulated battery gives to the ADC, and what that stands for where the conversion of the family is known. */
function readings(facts, phone) {
  const known = families[phone.family]?.battery, all = []
  const channel = name => {
    const where = known?.channels[name]
    return typeof where === 'string' ? phone.parts.map(p => p.facts.get(where)?.values[0]).find(isNumber)?.number : where
  }
  const add = (name, label, convert) => {
    const fact = facts.get(name)
    fact?.values.forEach((value, i) => all.push([label(i), convert?.(value.number), value.number, channel(name), fact]))
  }
  if (['voltage-adc', 'lower-voltage-adc', 'type-adc', 'temperature-adc'].some(name => facts.has(name) && !numbers(facts.get(name).values))) return null
  const lower = facts.get('lower-voltage-adc')?.values.length
  add('lower-voltage-adc', i => `Voltage, ${plural(i + 1, 'bar')}`, known?.voltage)
  add('voltage-adc', () => lower ? 'Voltage, full' : 'Voltage', known?.voltage)
  add('type-adc', () => 'Type resistor (BSI)', known?.type)
  add('temperature-adc', () => 'Temperature (BTEMP)', known?.temperature)
  if (!all.length) return null
  const channels = all.some(row => row[3] != null)
  return element('table', { class: 'readings' },
    element('thead', {}, element('tr', {}, element('td'), known && element('th', { scope: 'col' }, 'Value ', derived('Converted from the ADC reading as the firmware of this family does')),
      element('th', { scope: 'col' }, 'ADC', quiet(' of 1023')), channels && element('th', { scope: 'col' }, 'Channel'), element('td'), element('td', { class: 'at' }))),
    element('tbody', {}, all.map(([label, value, adc, input, fact]) => element('tr', {}, element('th', { scope: 'row' }, label),
      known && element('td', { class: 'value' }, value ?? '–'), element('td', {}, String(adc)), channels && element('td', {}, String(input ?? '–')),
      element('td', {}, mark(fact.evidence)), element('td', { class: 'at' }, lineLink(fact.line))))))
}

// ---- The kinds of parts, in the order of the page. A fact has a label and how it is shown. ----

const irq = ['Interrupt GPIO', gpio], address = ['I²C address', plain], powerKey = ['Power-on key', values => text(values.map(keyName))]
const adc = one(n => `${n} of 1023`)
const core = 'Processor and memory'
const kinds = {
  lcd: { group: 'Display', title: 'Display', facts: {
    controller: ['Controller', plain], 'pixel-shape': ['Pixel aspect ratio', dot],
    border: ['Border', values => numbers(values, 2) && `${values[0].number}\u00A0px left and right, ${values[1].number}\u00A0px top and bottom`],
    'colours-unlit': ['Colours, backlight off', swatches], 'colours-lit': ['Colours, backlight on', swatches],
    'panel-id': ['Panel ID', plain], 'byte-time-ns': ['Write time per byte', unit('ns')], 'tearing-pin': ['Tearing-effect GPIO', gpio] } },
  keypad: { group: 'Keypad', title: 'Keypad', draw: matrix, drawn: ['keys'], facts: {
    'row-lines': ['Row lines', plain], 'column-lines': ['Column lines', plain], 'row-pins': ['Row GPIOs', plain], 'column-pins': ['Column GPIOs', plain],
    keys: ['Keys', values => list(values.filter(v => v !== '').map(v => typeof v === 'string' ? keyName(v) : v))] } },
  soc: { group: core, title: 'Baseband', facts: {
    version: ['Version register', plain], 'dsp-reset-ready': ['DSP reset-ready mask', plain], 'dsp-ping-pong': ['DSP loader with ping-pong buffers', plain] } },
  cpu: { group: core, title: 'CPU', facts: { 'clock-hz': ['Clock', clock] } },
  sram: { group: core, title: 'SRAM', facts: { size: ['Size', size] } },
  sdram: { group: core, title: 'SDRAM', facts: { size: ['Size', size], base: ['Base address', plain] } },
  'nor-flash': { group: core, title: 'Flash', draw: flashMap, facts: {
    size: ['Size', size], 'manufacturer-id': ['Manufacturer ID', maker], 'device-id': ['Device ID', plain], 'erase-blocks': ['Erase blocks', blocks],
    'erase-block-size': ['Erase block size', size], 'command-set': ['Command set', plain] } },
  settings: { group: core, title: 'EEPROM', facts: {
    offset: ['Offset', plain], 'journal-offset': ['Journal offset', plain], 'eeprom-size': ['Size', size] } },
  battery: { group: 'Power', title: 'Battery', note: 'Readings that the emulated battery gives to the firmware', draw: readings,
    drawn: ['voltage-adc', 'lower-voltage-adc', 'type-adc', 'temperature-adc'], marked: true, facts: {
      'voltage-adc': ['Voltage, ADC', adc], 'lower-voltage-adc': ['Lower voltages, ADC', plain], 'type-adc': ['Type resistor, ADC', adc],
      'temperature-adc': ['Temperature, ADC', adc] } },
  ccont: { group: 'Power', title: 'CCONT', facts: {
    'power-key': powerKey, 'battery-voltage-channel': ['ADC channel, battery voltage', plain],
    'battery-type-channel': ['ADC channel, type resistor', plain], 'battery-temperature-channel': ['ADC channel, temperature', plain] } },
  avilma: { group: 'Power', title: 'AVILMA', facts: { 'chip-id': ['Chip ID', plain], 'irq-pin': irq, 'power-key': powerKey } },
  betty: { group: 'Power', title: 'BETTY', facts: { 'chip-id': ['Chip ID', plain], 'irq-pin': irq } },
  buzzer: { group: 'Sound and haptics', title: 'Buzzer', draw: response, drawn: ['response'], facts: { response: ['Frequency response', plain] } },
  headset: { group: 'Sound and haptics', title: 'Headset', facts: { 'detect-pin': ['Plug-detect GPIO', gpio] } },
  'fm-radio': { group: 'Sound and haptics', title: 'FM radio', facts: { address, 'irq-pin': irq } },
  vibra: { group: 'Sound and haptics', title: 'Vibration motor', facts: {} },
  camera: { group: 'Camera and connectivity', title: 'Camera', facts: { address } },
  bcm2048: { group: 'Camera and connectivity', title: 'Bluetooth', facts: {
    'manufacturer-id': ['Manufacturer ID', plain], 'version-id': ['Version ID', plain], 'reset-pin': ['Reset GPIO', gpio],
    'host-wake-pin': ['Host-wake GPIO', gpio], 'cts-pin': ['CTS GPIO', gpio] } },
  usb: { group: 'Camera and connectivity', title: 'USB', facts: {} },
  'card-slot': { group: 'Camera and connectivity', title: 'Memory card slot', facts: { 'detect-pin': ['Card-detect GPIO', gpio] } },
  'i2c-chip': { group: 'More peripherals', title: 'I²C device', facts: { address, 'reset-values': ['Reset values', registers] } },
  firmware: { group: 'Firmware', title: 'Firmware', facts: {
    'program-va': ['Link address', plain], 'started-after-ms': ['First screen within', milliseconds], 'fake-sim': ['Built-in fake SIM', plain],
    'hardware-version': ['Factory hardware version', plain], 'synthetic-drm-key': ['Synthetic DRM key', plain] } },
}
const OTHER = 'Other components'

// ---- The page ----

const marks = { H: 'Two or more sources', M: 'Single source', I: 'Inferred or placeholder' }
const mark = tag => tag && element('span', { class: `mark ${tag}`, role: 'img', 'aria-label': marks[tag], title: marks[tag] })
const derived = why => element('span', { class: 'mark derived', role: 'img', 'aria-label': `Derived. ${why}`, title: why })
const lineLink = line => element('a', { href: `#L${line}`, 'aria-label': `Line ${line} of the file` }, String(line))

/** What follows from the family or from IDs: [label, value, why]. */
function implied(part, phone) {
  const family = families[phone.family]
  const all = [...family?.always[part.kind] ?? [], ...family?.parts[part.kind] ?? []].map(row => [...row, `From the family ${phone.family}`])
  // What the kind of the part says by itself. Settings in the flash take the place of the EEPROM chip that older phones have:
  // 2026-12-26-3310-hardware.md, 2.4.
  if (part.kind === 'nor-flash') all.unshift(['Type', 'NOR', 'From the component nor-flash'])
  if (part.kind === 'settings') all.unshift(['Type', 'Emulated in NOR flash, no separate chip', 'From the component settings'])
  const number = name => numbers(part.facts.get(name)?.values ?? [], 1)?.[0]
  const chip = (found, why, label = 'Type') => found && all.push(['Part', found[0], why], ...found[1] ? [[label, found[1], why]] : [])
  if (part.kind === 'nor-flash') chip(flashChips.find(([maker, device]) => maker === number('manufacturer-id') && device === number('device-id'))?.slice(2), 'Identified by manufacturer and device ID', 'Organisation')
  if (part.kind === 'bcm2048') chip(bluetoothChips[number('manufacturer-id')], 'Identified by its manufacturer ID')
  if (part.kind === 'i2c-chip') chip(Object.hasOwn(i2cChips, part.id) ? i2cChips[part.id] : null, 'Identified by its name in the file')
  // radio-bcm2048.c of Linux: the receiver is the other half of that chip, at this address.
  if (part.kind === 'fm-radio' && number('address') === 0x22 && phone.parts.some(p => p.kind === 'bcm2048')) chip(['Broadcom BCM2048'], 'Identified by its address and the Bluetooth chip')
  const controller = part.kind === 'lcd' && part.facts.get('controller')?.values[0]
  if (typeof controller === 'string' && Object.hasOwn(controllers, controller)) {
    all.push(...controllers[controller].map(row => [...row, 'From the controller']),
      ...(family?.controllers?.[controller] ?? []).map(row => [...row, 'How the firmware of this family drives the controller']))
  }
  // What the file says itself counts.
  return all.filter(([label]) => !(label === 'Clock' && part.facts.has('clock-hz')) && !(label === 'Command set' && part.facts.has('command-set')))
}

/** The rows of a part: those that this page knows in its own order, then the others as the file has them. */
function rows(part, kind, hidden, phone) {
  const facts = new Map(part.facts), all = []
  const more = implied(part, phone).map(([label, value, why]) => ({ label, value, why }))
  const both = kind.group && dots(facts)
  if (both) {
    const width = facts.get('width'), tags = [width.evidence, facts.get('height').evidence]
    const million = both.width * both.height / 1e6
    all.push({ label: 'Resolution', value: [`${both.width} × ${both.height}`, million >= 1 ? quiet(` ${million.toFixed(1)}\u00A0MP`) : ''],
      tag: ['I', 'M', 'H'].find(tag => tags.includes(tag)), line: width.line })
    facts.delete('width')
    facts.delete('height')
  }
  if (part.kind !== 'lcd') all.push(...more)
  for (const [name, [label, show]] of Object.entries(kind.facts)) {
    const fact = facts.get(name)
    facts.delete(name)
    if (fact && !hidden.includes(name)) all.push({ label, value: show(fact.values, phone) ?? plain(fact.values), tag: fact.evidence, line: fact.line })
    if (name === 'controller') all.push(...more) // they explain it
  }
  for (const [name, fact] of facts) all.push({ label: code(name), value: plain(fact.values), tag: fact.evidence, line: fact.line })
  return all
}

function section(part, phone) {
  const kind = kinds[part.kind] ?? { title: part.kind, facts: {} }
  const picture = kind.draw?.(part.facts, phone)
  const facts = rows(part, kind, picture ? kind.drawn ?? [] : [], phone)
  // What is in a picture needs its mark and its line, too.
  const seen = picture && kind.drawn && !kind.marked ? part.facts.get(kind.drawn[0]) : null
  if (!part.facts.size && part.line) facts.push({ label: part.kind in kinds ? 'Status' : '', value: 'Present', tag: part.evidence, line: part.line })
  return element('section', { class: 'part' },
    element('div', { class: 'title' },
      // Where the group has the same name, only screen readers need it twice.
      element('h3', { class: kind.title === kind.group && !seen && part.id === part.kind ? 'hidden' : null },
        kinds[part.kind] ? kind.title : code(part.kind), part.id !== part.kind ? [' ', code(part.id)] : null,
        seen ? [' ', mark(seen.evidence), ' ', element('span', { class: 'at' }, lineLink(seen.line))] : null),
      kind.note ? element('p', { class: 'note' }, kind.note) : null),
    element('div', {}, picture,
      facts.length ? element('table', { class: 'facts' }, element('tbody', {}, facts.map(({ label, value, tag, line, why }) =>
        element('tr', {}, element('th', { scope: 'row' }, label), element('td', {}, value), element('td', {}, why ? derived(why) : mark(tag)),
          element('td', { class: 'at' }, line && lineLink(line)))))) : null))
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
  const family = families[phone.family], cpu = new Map(family?.always.cpu)
  return element('dl', { class: 'summary' }, [['Model', phone.code], ['Family', family?.name ?? phone.family], ['CPU', cpu.get('Core')],
    ['Clock', hertz ? clock([{ number: hertz }]) : cpu.get('Clock')], ['RAM', memory && bytes(memory)], ['Flash', flash && bytes(flash)],
    ['Display', size && `${size.width} × ${size.height}`], ['Keys', keys || null]].filter(([, value]) => value)
    .map(([label, value]) => element('div', {}, element('dt', {}, label), element('dd', {}, String(value)))))
}

/** What else there is about a phone of ours: its firmware and the docs of its generation. */
function more(stem) {
  const docs = cards.find(card => card.stem === stem)?.card.dataset
  return stem && element('p', { class: 'more-about' },
    page.dataset.firmware.split(' ').includes(stem) && element('a', { href: `../firmware-links/${stem}/` }, 'Firmware'),
    docs?.handbook && element('a', { href: `../${docs.handbook}` }, `${docs.generation} docs`))
}

/** The parts and facts that this page has no words for. */
function unknown(phone) {
  return phone.parts.flatMap(part => {
    const kind = kinds[part.kind]
    if (!kind) return [part.id]
    return [...part.facts.keys()].filter(name => !(name in kind.facts) && !(['lcd', 'camera'].includes(part.kind) && ['width', 'height'].includes(name))).map(name => `${name} in ${part.id}`)
  })
}

// ---- The gallery, one phone, and a file of the visitor ----

const page = document.getElementById('phone'), message = document.getElementById('message'), gallery = document.getElementById('gallery')
const title = document.getElementById('name'), steps = document.getElementById('steps')
const cards = [...gallery.querySelectorAll('li')].map(card => {
  const link = card.querySelector('a')
  const family = card.dataset.family, words = families[family]?.name ?? family
  card.querySelector('.family').textContent = words
  return { card, link, family, stem: new URL(link.href).searchParams.get('phone'), name: card.querySelector('b').textContent, text: `${link.textContent} ${family}`.toLowerCase() }
})
let latest = 0

const load = async stem => {
  const answer = await fetch(`models/${stem}.kdl`)
  if (!answer.ok) throw new Error('The file could not be loaded.')
  return answer.text()
}

/** `stem` is null for a file of the visitor. */
function heading(name, stem) {
  const at = cards.findIndex(card => card.stem === stem)
  const step = (card, way, label) => card && element('a', { href: card.link.getAttribute('href'), rel: way, 'aria-label': `${label}: ${card.name}` },
    way === 'prev' ? `← ${card.name}` : `${card.name} →`)
  title.textContent = name
  steps.replaceChildren(...[
    element('a', { href: './' }, 'All phones'),
    at > 0 && step(cards[at - 1], 'prev', 'Previous'),
    at >= 0 && step(cards[at + 1], 'next', 'Next'),
  ].filter(Boolean))
  steps.hidden = false
  gallery.hidden = true
  document.documentElement.classList.remove('one')
}

async function show(source, { stem = null, own }) {
  const phone = readPhone(source), turn = ++latest
  const known = await skin(phone).catch(() => null)
  if (turn !== latest) return
  document.title = `${phone.name}, tech specs - Nemu`
  heading(phone.name, stem)
  message.replaceChildren()
  const strange = unknown(phone)
  if (own) message.append(element('p', {}, `Your file ${own}, read on this device and not sent anywhere.`,
    strange.length ? ` Not known to Nemu and shown as in the file: ${strange.join(', ')}.` : ''))
  const groups = [...new Set(Object.values(kinds).map(kind => kind.group)), OTHER]
  const order = Object.keys(kinds)
  // Parts that every phone of the family has, also if the file has nothing to say about them.
  const silent = Object.keys(families[phone.family]?.always ?? {}).filter(kind => !phone.parts.some(part => part.kind === kind))
    .map(kind => ({ kind, id: kind, facts: new Map() }))
  const parts = [...phone.parts, ...silent].sort((a, b) => order.indexOf(a.kind) - order.indexOf(b.kind))
  closeTip()
  page.replaceChildren(
    element('aside', { 'aria-label': 'Overview' }, element('figure', { class: 'preview' }, known ?? front(phone),
      known ? null : element('figcaption', {}, 'Schematic front, generated from the file')), summary(phone), more(stem)),
    element('div', { class: 'groups' },
      element('p', { class: 'legend' }, Object.entries(marks).map(([tag, words]) => element('span', {}, element('span', { class: `mark ${tag}`, 'aria-hidden': 'true' }), ' ', words)),
        element('span', {}, element('span', { class: 'mark derived', 'aria-hidden': 'true' }), ' Derived from family or chip ID'),
        element('span', { class: 'at' }, code('42'), ' Line in the file')),
      groups.map(group => {
        const inside = parts.filter(part => (kinds[part.kind]?.group ?? OTHER) === group)
        const links = group === 'Firmware' ? phone.links : []
        return inside.length || links.length ? element('section', { class: 'group' }, element('h2', {}, group), inside.map(part => section(part, phone)),
          links.length ? element('section', { class: 'part' }, element('h3', {}, 'Downloads'), element('ul', { class: 'links' }, links.map(link =>
            element('li', {}, element('a', { href: link.address, rel: 'noreferrer nofollow' }, link.label), ' ', quiet(link.host))))) : null) : null
      }),
      memoryMap(phone),
      element('details', { class: 'source', id: 'source' }, element('summary', {}, 'KDL source'), element('pre', { tabindex: '0', 'aria-label': 'KDL source' }, element('code', {}, paint(source, true))))))
  page.hidden = false
  toLine()
}

/** Opens the source at the line that the address names. */
function toLine() {
  const line = /^#L\d+$/.test(location.hash) && document.getElementById(location.hash.slice(1))
  page.querySelector('.line.here')?.classList.remove('here')
  if (!line) return
  document.getElementById('source').open = true
  line.classList.add('here')
  line.scrollIntoView({ block: 'center' })
}
page.addEventListener('click', event => {
  const link = event.target.closest?.('a[href^="#L"]')
  if (!link || event.ctrlKey || event.metaKey || event.shiftKey || event.altKey) return
  event.preventDefault()
  history.replaceState(history.state, '', link.hash) // no step of its own for "back"
  toLine()
})

function complain(words, error, source) {
  latest++
  const near = error instanceof Mistake ? paint(source, false).slice(Math.max(0, error.line - 3), error.line + 2) : []
  near.find(line => line.dataset.n === String(error.line))?.classList.add('here')
  message.replaceChildren(element('div', { class: 'mistake', role: 'alert' }, element('h2', {}, words),
    element('p', {}, error instanceof Mistake ? `Line ${error.line}: ${error.message}.` : error.message), near.length ? element('pre', { tabindex: '0', 'aria-label': 'Lines around the error' }, element('code', {}, near)) : null))
  message.scrollIntoView({ block: 'nearest' })
}

async function open(file) {
  let source = ''
  try {
    if (file.size > 256 * 1024) throw new Mistake(1, 'the file is longer than 256 KB')
    source = await file.text()
    readPhone(source) // before the address changes
    history.pushState({ own: file.name, source }, '', './')
    await show(source, { own: file.name })
    scrollTo(0, 0)
  } catch (error) {
    complain(`${file.name} is not valid`, error, source)
  }
}

/** All phones. Those without a skin get a front made from their file. */
function showGallery() {
  latest++
  closeTip()
  document.title = 'Tech specs - Nemu'
  title.textContent = 'Tech specs'
  message.replaceChildren()
  page.hidden = steps.hidden = true
  page.replaceChildren()
  gallery.hidden = false
  for (const { card, stem } of cards) {
    const empty = card.querySelector('.empty')
    if (!empty) continue
    empty.classList.remove('empty')
    load(stem).then(source => {
      const drawing = front(readPhone(source))
      drawing.removeAttribute('role')
      drawing.removeAttribute('aria-label')
      drawing.setAttribute('aria-hidden', 'true')
      empty.append(drawing)
    }).catch(() => {})
  }
}

// With a few phones one sees them all, and there is nothing to search.
const form = document.getElementById('filter'), found = document.getElementById('found')
form.hidden = cards.length <= 8
const byFamily = new Map([['', 'All families'], ...cards.map(({ family }) => [family, families[family]?.name ?? family])])
document.getElementById('families').append(...[...byFamily].map(([family, name]) => {
  const choice = element('input', { type: 'radio', name: 'family', value: family })
  choice.checked = !family
  return element('label', {}, choice, element('span', {}, name))
}))
function filter() {
  const words = form.elements.search.value.toLowerCase().split(/\s+/).filter(Boolean), family = form.elements.family.value
  let count = 0
  for (const { card, text, family: its } of cards) {
    card.hidden = (family && its !== family) || !words.every(word => text.includes(word))
    count += !card.hidden
  }
  found.textContent = count ? plural(count, 'phone') : 'No phone matches'
}
form.addEventListener('input', filter)
form.addEventListener('submit', event => event.preventDefault())
filter()

async function go() {
  if (history.state?.own) return show(history.state.source, { own: history.state.own })
  const stem = new URL(location.href).searchParams.get('phone')
  if (stem == null) return showGallery()
  if (!cards.some(card => card.stem === stem)) {
    showGallery()
    document.documentElement.classList.remove('one')
    return complain('No such phone', new Error('Choose one below, or open a file.'), '')
  }
  const turn = ++latest
  try {
    const source = await load(stem)
    if (turn === latest) await show(source, { stem })
  } catch (error) {
    heading(stem, stem)
    page.hidden = true
    complain('This phone cannot be shown', error, '')
  }
}

document.addEventListener('click', event => {
  const link = event.target.closest?.('#gallery a, #steps a')
  if (!link || link.origin !== location.origin || link.pathname !== location.pathname ||
      event.ctrlKey || event.metaKey || event.shiftKey || event.altKey) return
  event.preventDefault()
  history.pushState(null, '', link.href)
  Promise.resolve(go()).then(() => {
    scrollTo(0, 0)
    title.focus({ preventScroll: true }) // the link that had it is gone
  })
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
