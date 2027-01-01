// The files and versions are already in the HTML. JavaScript only filters them.
const form = document.querySelector('.filters')
const search = document.getElementById('search'), language = document.getElementById('language')
const results = document.getElementById('results')
const versions = [...document.querySelectorAll('.version')].map(section => ({
  section,
  rows: [...section.querySelectorAll('li')].map(row => ({
    row,
    words: [row.dataset.version, ...[...row.querySelectorAll('p')].map(part => part.textContent)].join(' ').toLowerCase().split(/[\s(),·]+/),
    languages: row.dataset.languages.split(' '), product: row.dataset.product.toLowerCase(),
  })),
}))
let filtering = false
let opened = []
function filter() {
  const words = search.value.toLowerCase().split(/[\s,]+/).filter(Boolean)
  const active = words.length > 0 || language.value !== ''
  if (active && !filtering) opened = versions.map(({ section }) => section.open)
  let count = 0
  versions.forEach(({ section, rows }, index) => {
    let visible = 0
    rows.forEach(({ row, words: text, languages, product }) => {
      row.hidden = !(words.every(word => product.startsWith(word) || text.some(part => part.startsWith(word) || part.length > 2 && word.startsWith(part))) && (!language.value || languages.includes(language.value)))
      if (!row.hidden) visible++
    })
    section.hidden = visible === 0
    if (active) section.open = visible > 0
    else if (filtering) section.open = opened[index]
    count += visible
  })
  filtering = active
  results.textContent = count ? `${count} variant${count === 1 ? '' : 's'}` : 'No variant fits.'
}
form.addEventListener('input', filter)
form.addEventListener('submit', event => event.preventDefault())
form.addEventListener('reset', () => { search.value = ''; language.value = ''; filter() })
form.hidden = false
filter()
