// The text of a file with colours and line numbers.

const TOKEN = /(\/\/[^\n]*|\/\*[^]*?\*\/)|("(?:\\.|[^"\\\n])*"?)|(#\w+)|([^\s{}()[\]/\\"=;#]+)(?=\s*=)|([^\s{}()[\]/\\"=;#]+)|([{};\n])|[^]/g

/** One element for each line, with the ID `L…` if `ids`. */
export function paint(source, ids) {
  const lines = []
  let line
  const next = () => {
    line = document.createElement('span')
    line.className = 'line'
    line.dataset.n = lines.length + 1
    if (ids) line.id = `L${lines.length + 1}`
    lines.push(line)
  }
  const add = (kind, text) => text.split('\n').forEach((part, i) => {
    if (i) next()
    if (!part) return
    if (!kind) return line.append(part)
    const made = document.createElement('span')
    made.className = kind
    made.textContent = part
    line.append(made)
  })
  next()
  let first = true // the next word is the name of a node
  let joined = false // `\` at the end of a line: the node goes on
  for (const [all, comment, text, flag, property, word, mark] of source.matchAll(TOKEN)) {
    if (comment) add('comment', comment)
    else if (text) add('text', text)
    else if (flag) add('number', flag)
    else if (property) add('property', property)
    else if (word) add(first ? 'node' : /^[\d+.-]/.test(word) ? 'number' : 'text', word)
    else add(null, all)
    if (mark) {
      first = mark !== '\n' || !joined
      joined = false
    } else if (all === '\\') joined = true
    else if (all.trim() && !comment) first = false
  }
  return lines
}
