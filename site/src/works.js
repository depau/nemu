// What works on which phone. The matrix of all phones and the one on the page of each phone are both made from this file, so they
// cannot disagree. What a phone is made of comes from its file in models/. The website is not built if a part there has no state
// here, or if something here needs a part that the phone does not have.
//
// Only what somebody has seen counts as working: a test, a run that is described in docs/, or the release notes. The rest is
// `untried`. A phone must be named for each state, so that a new one claims nothing by itself; only `none` and `no` can stand for
// a whole generation.
import { readFileSync } from 'node:fs'
import { phones } from './phones.js'
import { readPhone } from './scripts/kdl.js'
import { bluetoothChips, families, flashChips, i2cChips } from './scripts/known.js'

/** The states, with the words for them. */
export const states = { yes: 'Works', part: 'Partly', no: 'Does not work', none: 'Not in this phone', untried: 'Not tried' }

const notes = {
  sound: 'Both sides hear each other. Tried with the 3310 and the 2700c, and not yet with a real microphone.',
  pictures: 'Small black and white pictures on the monochrome phones, photos (MMS) on Series 40. For photos, save the settings that Nemu sends to the phone.',
  receive: 'Receiving works. Sending was not tried.',
  tunes: 'The piano presses the keys of the composer. The 8210 and the Series 40 phones have none, so they get tunes as messages. Series 40 only in the nightly builds yet.',
  socket: 'The real phone takes one. Nemu does not have that yet.',
  lights: 'The music keys have a light of their own on the real phone. In Nemu they light up with the others.',
  rest: 'The alarm rings as long as the phone runs. When Nemu lets the phone sleep in the background, it stays silent.',
  battery: 'Nemu sets the level only when the phone turns on.',
  radio: 'The stations come from the internet. As on the real phone, a headset must be plugged in, which you do in Nemu.',
  restart: 'The video is saved and plays, but in Nemu the phone restarts after recording it.',
  gateway: 'Nemu turns the web pages of today into simple ones that this phone can show.',
  page: 'Nemu has a page of its own for the browser of the phone. On the 3330 it has only links, as that phone takes no games.',
  small: 'Only small games, up to about 48 KB, as they were made from 2002 to 2004.',
  near: 'Also between phones on two devices, if you link them in Nemu.',
  pairing: 'Pairing with a 2700c works. Files and games were not tried.',
  adapter: 'You need a USB Bluetooth adapter.',
  light: 'Snake for two and sending contacts, also between two devices that you link in Nemu. Not tried with a real computer.',
  dark: 'Nemu does not connect it to anything yet.',
  service: 'As over the data cable of that time, for programs such as Gammu.',
  storage: 'The computer can read the files of the phone. The mode “Data storage” was not tried.',
  bought: 'Tried with Asphalt 4 and Brain Challenge 2.',
}

// A group has its name and its rows. A row has a name, `id`, sometimes `next` (only in the nightly builds), `note` for all phones
// and `start` (also on the start page), and the phones for each state: `mono` and `s40` are all of a generation.
// Above each row: where that was seen.
const groups = [
  ['The phone itself', [
    // crates/nemu-family-dct3/tests, docs/re, docs/bringup
    { id: 'start', name: 'Turning on, and the menus', yes: 'nsm3 nhm5 nhm6 nhm2 rm146 rm217 rm303 rm495 rm561' },
    // every key pressed: tests nsm3.rs, nhm2.rs, stock.rs, 2027-01-01-3330.md, the KDL files of the others
    { id: 'keys', name: 'All keys', yes: 'nsm3 nhm5 nhm6 nhm2 rm146 rm217 rm303 rm495 rm561' },
    // rm146-notes.md, "Which way the slider is"; tried by the owner, 2027-01-02
    { id: 'slider', name: 'Sliding it open and closed', yes: 'rm146', none: 'mono rm217 rm303 rm495 rm561' },
    // 2027-01-01-3330.md, comment in nsm3.kdl, rm146-notes.md, rm495-notes.md "Still open", test backlight_dims_before_the_panel_sleeps
    { id: 'lights', name: 'Lights of display and keys', yes: 'nsm3 nhm5 nhm6 nhm2 rm146 rm561', part: [['rm495', 'lights']], untried: 'rm217 rm303' },
    // tests stock.rs, nhm2.rs, nhm6.rs, nsm3.rs; 2026-12-27-rm561-dsp-audio.md; all tried by the owner on a Pixel 9 Pro, 2027-01-02
    { id: 'vibration', name: 'Vibration', yes: 'nsm3 nhm5 nhm6 nhm2 rm146 rm217 rm303 rm495 rm561' },
    // the_clock_… in tests of nhm2, stock and nsm3; 3330.md; rm303-notes.md; rm561-clock-advance.md
    { id: 'clock', name: 'Clock and date', yes: 'nsm3 nhm5 nhm6 nhm2 rm303 rm495 rm561', untried: 'rm146 rm217' },
    // an_alarm_rings_… in nhm2, nhm6, nsm3; docs/os/dct3/05-messages.md for the 3310; Machine::next_alarm knows none for the family dct3
    { id: 'alarm', name: 'Alarm clock', part: [['nsm3 nhm5 nhm6 nhm2', 'rest']], yes: 'rm495 rm561', untried: 'rm146 rm217 rm303' },
    // 2027-01-01-3330.md; tests; rm146-notes.md "Battery, lights and display"; feature inventory 3.9
    { id: 'battery', name: 'Shows the battery level of your device', part: [['nsm3 nhm5 nhm6 nhm2', 'battery']], yes: 'rm146 rm495 rm561', untried: 'rm217 rm303' },
    // tests stock.rs, nhm2.rs, nhm6.rs, nsm3.rs; feature inventory 3.9; 02b-2700-and-5300.md
    { id: 'charger', name: 'Charging', yes: 'nsm3 nhm5 nhm6 nhm2 rm146 rm561', untried: 'rm217 rm303 rm495' },
    // crates/nemu-host/src/model.rs: every phone can have Nemu's card
    { id: 'sim', name: 'SIM card', yes: 'nsm3 nhm5 nhm6 nhm2 rm146 rm217 rm303 rm495 rm561' },
    // tried with all nine, and by the owner, 2027-01-02
    { id: 'off', name: 'Turning off, as on the real phone', next: true, yes: 'nsm3 nhm5 nhm6 nhm2 rm146 rm217 rm303 rm495 rm561' },
    // settings.rs and snapshot_tests.rs of the 3310; 2027-01-01-rm561-native-software.md: no BB5 phone with Series 40 has one
    { id: 'monitor', name: 'Net Monitor, the hidden service menu', next: true, yes: 'nhm5', untried: 'nsm3 nhm6 nhm2', none: 's40' },
    // release 0.5.0; snapshot tests of each
    { id: 'snapshots', name: 'Snapshots: save a moment, go back to it', start: true, yes: 'nsm3 nhm5 nhm6 nhm2 rm146 rm217 rm303 rm495 rm561' },
  ]],
  ['Calls and messages', [
    // tests calls.rs, nsm3.rs, nhm2.rs, nhm6.rs; docs/re; README
    { id: 'calls', name: 'Calls between phones', start: true, note: 'sound', yes: 'nsm3 nhm5 nhm6 nhm2 rm146 rm217 rm303 rm495 rm561' },
    { id: 'texts', name: 'Texts', start: true, note: 'near', yes: 'nsm3 nhm5 nhm6 nhm2 rm146 rm217 rm303 rm495 rm561' },
    // tests pictures_and_tunes_come_in, a_picture_message_…; releases 0.2.0 and 0.5.0; 2026-12-28-multimedia-messages.md
    { id: 'pictures', name: 'Picture messages', start: true, note: 'pictures', yes: 'nsm3 nhm5 nhm6 nhm2 rm217 rm303 rm561', part: [['rm146 rm495', 'receive']] },
    // `composer` in model.rs; tests composer.rs, nhm2.rs, nhm6.rs, nsm3.rs; 2026-12-28-text-messages.md for Series 40
    { id: 'tunes', name: 'Ringing tones that you play on Nemu’s piano', start: true, note: 'tunes', yes: 'nsm3 nhm5 nhm6 nhm2 rm146 rm217 rm303 rm495 rm561' },
    // tests of nhm2, nhm6, nsm3; docs/os/dct3/08-software.md; 2026-12-28-text-messages.md: a tune of a 3310 in the 2700 classic
    { id: 'toned', name: 'Ringing tones from another phone', yes: 'nsm3 nhm5 nhm6 nhm2 rm146 rm217 rm303 rm495 rm561' },
  ]],
  ['Sound and camera', [
    { id: 'tones', name: 'Ringing and key tones', yes: 'nsm3 nhm5 nhm6 nhm2 rm146 rm217 rm303 rm495 rm561' },
    // docs/re of each; 2026-12-27-rm561-feature-inventory.md
    { id: 'music', name: 'Music player', start: true, yes: 'rm146 rm217 rm303 rm495 rm561', none: 'mono' },
    { id: 'radio', name: 'FM radio', start: true, note: 'radio', yes: 'rm146 rm217 rm303 rm495 rm561', none: 'mono' },
    // Only the family rap has one in Nemu: `headset` in model.rs. The 3310 has a socket: 2026-12-26-3310-hardware.md
    { id: 'headset', name: 'Headset', yes: 'rm146 rm217 rm303 rm495 rm561', no: [['mono', 'socket']] },
    // feature inventory 3.4
    { id: 'recorder', name: 'Recording your voice', yes: 'rm561', untried: 'rm146 rm217 rm303 rm495', none: 'mono' },
    // 2026-12-27-rm561-camera.md; docs/re of the others
    { id: 'photos', name: 'Taking photos', start: true, yes: 'rm146 rm217 rm303 rm495 rm561', none: 'mono' },
    { id: 'videos', name: 'Recording videos', yes: 'rm146 rm217 rm495 rm561', part: [['rm303', 'restart']], none: 'mono' },
  ]],
  ['Online', [
    // tests nhm2.rs, nhm6.rs; docs/re; 2026-12-27-rm561-internet.md
    { id: 'internet', name: 'Internet', start: true, yes: ['rm146 rm217 rm303 rm495 rm561', ['nhm6 nhm2', 'gateway']], none: 'nsm3 nhm5' },
    // release 0.9.0; rm146: 02b-2700-and-5300.md; 5310 and 6300: games and themes tried
    { id: 'page', name: 'Games to download from Nemu’s page', start: true, note: 'page', yes: ['rm146 rm217 rm303 rm495 rm561', ['nhm2', 'small']], none: 'nsm3 nhm5 nhm6' },
  ]],
  ['Connections', [
    // 2026-12-27-rm561-bluetooth.md; docs/re
    { id: 'bluetooth', name: 'Bluetooth between emulators', start: true, note: 'near', yes: 'rm217 rm303 rm495 rm561', part: [['rm146', 'pairing']], none: 'mono' },
    { id: 'real', name: 'Bluetooth with real devices', start: true, note: 'adapter', yes: 'rm561', untried: 'rm146 rm217 rm303 rm495', none: 'mono' },
    // 2027-01-01-8210.md; rm146.kdl; user guide of the 2700 in docs/os/bb5/09-connections.md; lpcwiki for the 5310 and the 6300
    { id: 'infrared', name: 'Infrared', start: true, part: [['nsm3', 'light']], no: [['rm146', 'dark']], none: 'nhm5 nhm6 nhm2 rm217 rm303 rm495 rm561' },
    // 2026-12-27-rm561-usb.md; docs/re; tests the_serial_port_…
    { id: 'cable', name: 'Cable to a computer', start: true, yes: ['rm146 rm217 rm303 rm561', ['nsm3 nhm5 nhm6 nhm2', 'service']], part: [['rm495', 'storage']] },
    // docs/re; feature inventory 3.2
    { id: 'card', name: 'Memory card', start: true, yes: 'rm146 rm217 rm303 rm495 rm561', none: 'mono' },
  ]],
  ['Games and apps', [
    // tests snake_…; 2027-01-01-3330.md; docs/re
    { id: 'games', name: 'The games that came with it', start: true, yes: 'nsm3 nhm5 nhm6 nhm2 rm146 rm217 rm303 rm495 rm561' },
    // 2026-12-31-3410-java.md; a downloaded game on each of the others
    { id: 'java', name: 'Java games and apps that you add', start: true, yes: ['rm146 rm217 rm303 rm495 rm561', ['nhm2', 'small']], none: 'nsm3 nhm5 nhm6' },
    // crates/nemu-host/src/phones/games.rs; tried by the owner on the 2700 classic with 9.95, 2027-01-02
    { id: 'unlock', name: 'Full versions of the demo games', next: true, yes: [['rm561', 'bought']], untried: 'rm146 rm217 rm303 rm495', none: 'mono' },
  ]],
]

// ---- The parts in the files of the phones ----

const number = (part, name) => part.facts.get(name)?.values[0]?.number
/** Only what somebody knows. What is a guess in the file, or copied from another phone, is not said here. */
const known = (part, name) => part?.facts.get(name)?.evidence === 'I' ? undefined : number(part, name)
const size = count => count >= 2 ** 20 ? `${count / 2 ** 20} MB` : `${count / 2 ** 10} KB`
const clock = phone => {
  const hertz = phone.family === 'dct3' ? 13e6 : known(phone.parts.find(p => p.kind === 'cpu'), 'clock-hz')
  return [families[phone.family].always.cpu[0][1], hertz && `${hertz / 1e6} MHz`].filter(Boolean).join(', ')
}
const keysOf = (part, phone) => new Set([...part.facts.get('keys').values, ...part.facts.get('direct-keys')?.values ?? [], ...phone.parts.flatMap(p => p.facts.get('power-key')?.values ?? [])].filter(Boolean)).size
/** The older phones have Retu and Tahvo in the places of these two, which only the words in their files say. */
const chip = (name, older) => (_, phone) => new RegExp(`// ${older} \\d`).test(phone.source) ? older : name
const memory = part => known(part, 'size') && size(known(part, 'size'))

/** For each kind of component: the parts that it stands for, with what each is and the rows above that show if it works. */
const parts = {
  soc: [['Processor', (_, phone) => `TI MAD2, ${clock(phone)}`, 'start'], ['Vibration motor', null, 'vibration'], ['Lights of display and keys', null, 'lights'], ['Contacts for a data cable', () => 'FBUS', 'cable']],
  cpu: [['Processor', (_, phone) => clock(phone), 'start'], ['SIM card', null, 'sim']],
  'nor-flash': [['Storage', part => [memory(part), flashChips.find(([maker, device]) => maker === number(part, 'manufacturer-id') && device === known(part, 'device-id'))?.[2]].filter(Boolean).join(', '), 'start']],
  sram: [['Memory', memory, 'start']],
  sdram: [['Memory', memory, 'start']],
  lcd: [['Display', part => `${number(part, 'width')} × ${number(part, 'height')}, ${part.facts.get('controller').values[0] === 'pcd8544' ? 'monochrome' : 'colour'}`, 'start']],
  keypad: [['Keypad', (part, phone) => `${keysOf(part, phone)} keys`, 'keys']],
  slider: [['Slide', null, 'slider']],
  ccont: [['Clock', () => 'CCONT', 'clock alarm'], ['Charging', () => 'CCONT', 'charger'], ['SIM card', () => 'CCONT', 'sim']],
  avilma: [['Clock', chip('AVILMA', 'Retu'), 'clock alarm'], ['Loudspeaker', chip('AVILMA', 'Retu'), 'tones music']],
  betty: [['Charging', chip('BETTY', 'Tahvo'), 'charger'], ['Lights of display and keys', chip('BETTY', 'Tahvo'), 'lights']],
  battery: [['Battery', (part, phone) => phone.family === 'dct3' && known(part, 'type-adc') && families.dct3.battery.type(number(part, 'type-adc')).match(/\((.+)\)/)?.[1], 'battery']],
  buzzer: [['Ringer', null, 'tones']],
  vibra: [['Vibration motor', null, 'vibration']],
  headset: [['Headset socket', null, 'headset']],
  stw5210: [['Sound in the headset', () => 'STW5210', 'headset']],
  tlv320dac33: [['Sound in the headset', () => 'TLV320DAC33', 'headset']],
  'i2c-chip': [[part => part.id === 'lp5521' ? 'Lights of display and keys' : 'Sound in the headset', part => i2cChips[part.id][0], part => part.id === 'lp5521' ? 'lights' : 'headset']],
  'fm-radio': [['FM radio', () => 'Broadcom BCM2048', 'radio']],
  tea5760: [['FM radio', () => 'TEA5760', 'radio']],
  tea5761: [['FM radio', () => 'TEA5761', 'radio']],
  camera: [['Camera', part => `${number(part, 'width')} × ${number(part, 'height')}`, 'photos videos']],
  bcm2048: [['Bluetooth between emulators', part => number(part, 'manufacturer-id') >> 4 === 2 ? 'CSR BlueCore4' : bluetoothChips[number(part, 'manufacturer-id')][0], 'bluetooth'], ['Bluetooth with real devices', null, 'real']],
  infrared: [['Infrared port', null, 'infrared']],
  usb: [['USB socket', null, 'cable']],
  'card-slot': [['Memory card slot', () => 'microSD', 'card']],
}
const hangs = new Set([...Object.values(parts).flat().flatMap(([, , shows]) => shows.call ? [] : shows.split(' '))])
const software = ['firmware', 'settings'] // not parts that one can touch

// ---- Together, with the checks ----

const fault = words => { throw new Error(`src/works.js: ${words}`) }
const rows = new Map(groups.flatMap(([, all]) => all).map(row => [row.id, row]))
const generations = { mono: 'dct3', s40: 'bb5' }

/** The state of a row for each phone: { state, note }. */
function spread(row) {
  const cells = {}
  for (const state of Object.keys(states)) for (const entry of [row[state] ?? []].flat()) {
    const [names, note] = [entry].flat()
    for (const name of names.split(' ')) {
      if (generations[name] && !['no', 'none'].includes(state)) fault(`${row.id}: name each phone for “${state}”`)
      const stems = generations[name] ? phones.filter(phone => phone.generation === generations[name]).map(phone => phone.stem) : [name]
      for (const stem of stems) cells[stem] = cells[stem] ? fault(`${row.id}: ${stem} stands there twice`) : { state, note }
    }
  }
  for (const { stem } of phones) cells[stem] ?? fault(`${row.id}: nothing about ${stem}`)
  for (const stem of Object.keys(cells)) if (!phones.some(phone => phone.stem === stem)) fault(`${row.id}: no phone ${stem}`)
  return cells
}
// A pair such as ['nhm2', 'small'] has a note, and stands in a list of its own.
const cells = new Map([...rows].map(([id, row]) => [id, spread(row)]))

const made = new Map(phones.map(({ stem }) => {
  const source = readFileSync(`../models/${stem}.kdl`, 'utf8'), phone = { ...readPhone(source), source }
  // Nemu has no component for infrared yet, the files only speak of it.
  if (/^ *\/\/ (- Infrared: |The infrared port )/m.test(source)) phone.parts.push({ kind: 'infrared', id: 'infrared', facts: new Map() })
  const all = phone.parts.filter(({ kind }) => !software.includes(kind)).flatMap(part => (parts[part.kind] ?? fault(`${stem}.kdl has a ${part.kind}, and nothing here says if it works`))
    .map(([name, what, shows]) => ({ name: name.call ? name(part) : name, what: what?.(part, phone), shows: (shows.call ? shows(part) : shows).split(' ') })))
    // Two chips that do one thing for the user are one line.
    .reduce((its, part) => {
      const same = its.find(({ name }) => name === part.name)
      if (!same) return [...its, part]
      same.what = [same.what, part.what].filter(Boolean).join(', ')
      same.shows = [...new Set([...same.shows, ...part.shows])]
      return its
    }, [])
  for (const [id, row] of cells) {
    const { state } = row[stem], has = all.some(part => part.shows.includes(id))
    if (has && state === 'none') fault(`${id}: ${stem}.kdl has a part for it, so it cannot be “none”`)
    if (!has && hangs.has(id) && !['no', 'none'].includes(state)) fault(`${id}: ${stem}.kdl has no part for it, so it cannot be “${state}”`)
  }
  return [stem, all]
}))

/** Gives each note its number, in the order in which they are read. */
function numbered() {
  const used = []
  return {
    used,
    take(key, place) {
      if (!key) return []
      notes[key] ?? fault(`no note ${key}`)
      const at = used.find(note => note.key === key) ?? used[used.push({ key, number: used.length + 1, text: notes[key], places: [] }) - 1]
      if (!at.places.includes(place)) at.places.push(place)
      return [at.number]
    },
  }
}

/** The matrix of these phones: groups of rows, and the notes. `short`: only the rows of the start page. */
export function matrix(columns, short = false) {
  const { used, take } = numbered()
  const all = groups.map(([name, its]) => ({ name, rows: its.filter(row => !short || row.start).map(row => ({
    ...row, notes: take(row.note, row.id), cells: columns.map(({ stem }) => ({ ...cells.get(row.id)[stem], notes: take(cells.get(row.id)[stem].note, row.id) })),
  })) }))
  return { groups: all.filter(group => group.rows.length), notes: used }
}

/** The parts of one phone. A part works if all that hangs on it does. */
export function device({ stem }) {
  const { used, take } = numbered()
  const its = made.get(stem).map(({ name, what, shows }, at) => {
    const found = shows.map(id => cells.get(id)[stem]), kinds = new Set(found.map(({ state }) => state))
    const untried = found.length > 1 && kinds.size > 1 ? shows.filter((_, i) => found[i].state === 'untried').map(id => rows.get(id).name) : []
    return { id: `part-${at}`, name, what, state: kinds.size === 1 ? found[0].state : 'part', untried,
      notes: [...new Set(shows.flatMap((id, i) => [rows.get(id).note, found[i].note].flatMap(key => take(key, `part-${at}`))))] }
  })
  const missing = [...new Set(Object.values(parts).flat().filter(([name, , shows]) => !name.call && shows.split(' ').every(id => cells.get(id)[stem].state === 'none')).map(([name]) => name.replace(/^Bluetooth .*/, 'Bluetooth')))]
  return { parts: its, missing, notes: used }
}
