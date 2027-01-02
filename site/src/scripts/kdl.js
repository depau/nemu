// Reads the files of phones: the part of KDL that they use, and the same mistakes in the same words as Nemu itself,
// see crates/nemu-profile. The format is described in models/README.md.

const DEPTH = 3 // a model, a component in it, a fact in that
const MAX_SOURCE = 256 * 1024

export class Mistake extends Error {
  constructor(line, reason) {
    super(reason)
    this.line = line
  }
}

const short = text => text.length > 40 ? text.slice(0, 40) + '…' : text

/** A value is a text, `true` or `false`, or a number: { number, raw } with `raw` as it stands in the file. */
function value(word, line) {
  if (!/^[\d+.-]/.test(word)) return word
  const digits = word.replaceAll('_', '')
  const number = /^\+?\d+$/.test(digits) || /^0x[\da-f]+$/i.test(digits) ? Number(digits) : NaN
  if (!(number <= 0xFFFFFFFF)) throw new Mistake(line, `“${short(word)}” is not a whole number from 0 to 0xFFFFFFFF`)
  return { number, raw: word }
}

function* tokens(source) {
  let at = 0, line = 1
  const skip = count => {
    for (const end = at + count; at < end; at++) if (source[at] === '\n') line++
  }
  const wrong = reason => { throw new Mistake(line, reason) }
  while (at < source.length) {
    const c = source[at], start = line
    if (c === '\n' || c === ';') {
      skip(1)
      yield { kind: 'end', line: start }
    } else if (/[ \t\r\uFEFF]/.test(c)) {
      at++
    } else if (source.startsWith('//', at)) {
      while (at < source.length && source[at] !== '\n') at++
    } else if (source.startsWith('/*', at)) {
      let depth = 0
      do {
        if (at >= source.length) throw new Mistake(start, 'this comment has no end')
        const two = source.substr(at, 2)
        depth += two === '/*' ? 1 : two === '*/' ? -1 : 0
        skip(two === '/*' || two === '*/' ? 2 : 1)
      } while (depth)
    } else if (c === '\\') {
      const rest = /^\\[ \t\r]*(\/\/[^\n]*)?(\n|$)/.exec(source.slice(at))
      if (!rest) wrong('after “\\” the line must end')
      skip(rest[0].length)
    } else if ('{}='.includes(c)) {
      at++
      yield { kind: c, line }
    } else if (c === '"') {
      let text = ''
      for (at++; source[at] !== '"'; at++) {
        if (at >= source.length || source[at] === '\n') wrong('this text has no “"” at its end')
        if (source[at] === '\\' && !/["\\]/.test(source[++at] ?? '')) wrong('after “\\” in a text there can only be “\\” or “"”')
        text += source[at]
      }
      at++
      yield { kind: 'value', value: text, line }
    } else {
      const word = /^[^\s{}()[\]/\\"=;]*/.exec(source.slice(at, at + 300))[0]
      if (!word) wrong(`these files do not use “${c}”`)
      at += word.length
      if (c !== '#') yield { kind: 'word', word, line }
      else if (word === '#true' || word === '#false') yield { kind: 'value', value: word === '#true', line }
      else wrong(`“${short(word)}” is neither #true nor #false`)
    }
  }
}

/** The nodes up to the `}` of their parent, or to the end of the file. */
function nodes(read, depth, opened) {
  const all = []
  for (;;) {
    const first = read()
    if (!first) {
      if (depth) throw new Mistake(opened, 'this “{” has no “}”')
      return all
    }
    if (first.kind === 'end') continue
    if (first.kind === '}') {
      if (depth) return all
      throw new Mistake(first.line, 'this “}” has no “{”')
    }
    if (first.kind !== 'word') throw new Mistake(first.line, 'here a line must begin with a name')
    const node = { name: first.word, line: first.line, values: [], properties: [], children: [] }
    all.push(node)
    let word = null // a value, or the name of a property if a `=` follows
    for (;;) {
      const token = read()
      if (token?.kind === '=') {
        if (!word) throw new Mistake(token.line, 'before “=” there must be a name')
        const next = read()
        if (next?.kind !== 'word' && next?.kind !== 'value') throw new Mistake(token.line, `“${short(word.word)}=” has no value`)
        node.properties.push([word.word, next.kind === 'word' ? value(next.word, next.line) : next.value])
        word = null
        continue
      }
      if (word) node.values.push(value(word.word, word.line))
      word = null
      if (token?.kind === 'word') word = token
      else if (token?.kind === 'value') node.values.push(token.value)
      else if (token?.kind === '{') {
        if (depth + 1 === DEPTH) throw new Mistake(token.line, `“${short(node.name)}” cannot have a block`)
        node.children = nodes(read, depth + 1, token.line)
        break
      } else if (token?.kind === '}') {
        if (depth) return all
        throw new Mistake(token.line, 'this “}” has no “{”')
      } else break
    }
  }
}

const isText = text => typeof text === 'string' && text.length > 0 && [...text].length <= 100
  && !/[\u0000-\u001F\u007F-\u009F\u200B-\u200F\u2028-\u202E\u2060-\u206F\uFEFF]/.test(text)

function evidence(line, tag) {
  if (!['H', 'M', 'I'].includes(tag)) throw new Mistake(line, '“evidence” must be "H", "M" or "I"')
  return tag
}

function component(node) {
  if (node.values.length !== 1 || typeof node.values[0] !== 'string') throw new Mistake(node.line, `“${node.name}” needs one text`)
  const kind = node.values[0]
  const part = { kind, id: kind, line: node.line, evidence: null, facts: new Map() }
  const add = (name, line, values, tag) => {
    if (part.facts.has(name)) throw new Mistake(line, `“${short(name)}” stands twice in “${short(part.id)}”`)
    part.facts.set(name, { values, evidence: tag, line })
  }
  const beside = []
  for (const [name, value] of node.properties) {
    if (name === 'id' && typeof value === 'string') part.id = value
    else if (name === 'evidence') part.evidence = evidence(node.line, value)
    else beside.push([name, value])
  }
  for (const [name, value] of beside) add(name, node.line, [value], part.evidence)
  for (const fact of node.children) {
    let tag = part.evidence
    for (const [name, value] of fact.properties) {
      if (name !== 'evidence') throw new Mistake(fact.line, `“${short(fact.name)}” cannot have “${short(name)}=”`)
      tag = evidence(fact.line, value)
    }
    if (!fact.values.length) throw new Mistake(fact.line, `“${short(fact.name)}” has no value`)
    add(fact.name, fact.line, fact.values, tag)
  }
  return part
}

function link(node) {
  const [address, label] = node.values
  if (node.name !== 'link' || node.values.length !== 2 || typeof address !== 'string' || !isText(label))
    throw new Mistake(node.line, '“firmware-links” has only lines such as: link "https://example.org/" "what is there"')
  if (address.length > 500 || !/^https:\/\/[a-z\d-]+(\.[a-z\d-]+)+([/\\?#][\x21-\x7E]*)?$/i.test(address))
    throw new Mistake(node.line, 'the address of a “link” must start with “https://” and a host name')
  return { address, label, host: new URL(address).host }
}

/** What the file says about its phone. It may have parts and facts that Nemu does not know. */
export function readPhone(source) {
  if (new Blob([source]).size > MAX_SOURCE) throw new Mistake(1, 'the file is longer than 256 KB')
  const all = tokens(source)
  const [model, more] = nodes(() => all.next().value, 0, 1)
  if (model?.name !== 'model' || more) throw new Mistake(more?.line ?? model?.line ?? 1, 'the file must be one “model” with everything in its block')
  const properties = new Map(model.properties)
  for (const name of ['format', 'family', 'name'])
    if (!properties.has(name)) throw new Mistake(model.line, `“model” needs “${name}=”`)
  if (properties.get('format').number !== 1) throw new Mistake(model.line, 'only files with format=1 can be read')
  for (const name of ['family', 'name'])
    if (!isText(properties.get(name))) throw new Mistake(model.line, `“${name}=” must be text in quotes, up to 100 letters`)
  const released = properties.get('released') ?? ''
  if (properties.has('released') && !/^[12]\d{3}-(0[1-9]|1[0-2])$/.test(released)) throw new Mistake(model.line, '“released=” must be a year and a month in quotes, such as "2009-07"')
  const [code] = model.values
  if (model.values.length !== 1 || !/^[a-z\d](?:[\w.-]{0,38}[\w-])?$/i.test(code)) throw new Mistake(model.line, '“model” needs its code: up to 40 letters, digits, “.”, “_” and “-”, in quotes')

  const phone = { code, name: properties.get('name'), family: properties.get('family'), released, links: [], parts: [] }
  for (const node of model.children) {
    if (node.name === 'firmware-links') phone.links.push(...node.children.map(link))
    else if (node.name !== 'component') throw new Mistake(node.line, `a model has only “component” and “firmware-links”, not “${short(node.name)}”`)
    else {
      const part = component(node)
      if (phone.parts.some(other => other.id === part.id)) throw new Mistake(node.line, `there is already a component “${short(part.id)}”`)
      phone.parts.push(part)
    }
  }
  return phone
}
