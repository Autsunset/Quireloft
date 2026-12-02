// Offsets refer to the CodeMirror document, whose internal line separator is LF.
// Keep the original field spelling so that editing one cell touches only its range.
export function csvDelimiter(line) {
  let quoted = false, commas = 0, semis = 0
  for (const c of line) {
    if (c === '"') quoted = !quoted
    if (!quoted && c === ',') commas++
    if (!quoted && c === ';') semis++
  }
  return semis > commas ? ';' : ','
}

export function parseCsv(source, delimiter = ',') {
  const rows = []
  let row = [], position = 0, columns = 1
  while (true) {
    const from = position
    const quoted = source[position] === '"'
    let value
    if (quoted) {
      position++
      let part = position
      const pieces = []
      while (true) {
        const end = source.indexOf('"', position)
        if (end < 0) throw Error(`第 ${rows.length + 1} 行第 ${row.length + 1} 列的引号未闭合。`)
        pieces.push(source.slice(part, end))
        position = end + 1
        if (source[position] !== '"') break
        pieces.push('"')
        part = ++position
      }
      value = pieces.join('')
    } else {
      while (position < source.length && source[position] !== delimiter && !'\n\r"'.includes(source[position])) position++
      value = source.slice(from, position)
    }
    row.push({ from, to: position, value, quoted })
    if (source[position] === delimiter) {
      position++
      continue
    }
    if (position < source.length && !'\n\r'.includes(source[position])) {
      throw Error(`第 ${rows.length + 1} 行第 ${row.length} 列含有未转义的字符。`)
    }
    rows.push(row)
    columns = Math.max(columns, row.length)
    if (source[position] === '\r' && source[position + 1] === '\n') position++
    position++
    if (position >= source.length) break
    row = []
  }
  return { rows, columns }
}

export function cellChange(row, index, value, delimiter = ',') {
  const cell = row[index]
  if (cell?.value === value || (!cell && !value)) return null
  const encoded = cell?.quoted || value.includes(delimiter) || /["\r\n]/.test(value) ? `"${value.replaceAll('"', '""')}"` : value
  if (cell) return { from: cell.from, to: cell.to, insert: encoded }
  const end = row.at(-1).to
  return { from: end, to: end, insert: delimiter.repeat(index - row.length + 1) + encoded }
}

export function csvBoundaries(text, quoted) {
  let records = 0
  for (let i = 0; i < text.length; i++) {
    const ch = text.charCodeAt(i)
    if (ch === 34) quoted = !quoted
    if (ch === 10 && !quoted) records++
  }
  return { records, quoted, endsRecord: text.endsWith('\n') && !quoted }
}
