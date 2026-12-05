import { offsets } from './matches.js'

let engine, loading
export function prepareCsv(options) {
  loading ??= import('./engine/quireloft_text.js').then(async module => {
    await module.default(options)
    engine = module
  }).catch(error => {
    loading = null
    throw error
  })
  return loading
}

const wellFormed = text => text.isWellFormed?.() ?? !/[\uD800-\uDFFF]/u.test(text)
const codeUnits = text => Uint16Array.from({ length: text.length }, (_, i) => text.charCodeAt(i))
const endMask = 0x7fffffff

export function csvDelimiter(line) {
  return String.fromCharCode(engine.csv_delimiter(line))
}

export function csvBoundaries(text, quoted) {
  const [records, inQuote, endsRecord] = engine.csv_boundaries(text, quoted)
  return { records, quoted: !!inQuote, endsRecord: !!endsRecord }
}

// Keep ranges into the editor's UTF-16 source. Only decode field values that a caller reads.
export function parseCsv(source, delimiter = ',') {
  const code = delimiter.charCodeAt(0)
  const utf8 = code < 128 && wellFormed(source)
  const fields = utf8 ? engine.parse_csv(source, code) : engine.parse_csv_units(codeUnits(source), code)
  return new CsvTable(source, delimiter, fields, utf8)
}

class CsvTable {
  constructor(source, delimiter, fields, utf8) {
    this.source = source
    this.delimiter = delimiter
    this.fields = fields
    this.utf8 = utf8
    this.columns = fields[0]
    this.rowStarts = fields.subarray(fields[1])
    this.rowCount = this.rowStarts.length - 1
  }

  rowSize(row) { return this.rowStarts[row + 1] - this.rowStarts[row] }

  field(row, col) {
    return col < this.rowSize(row) ? 2 + (this.rowStarts[row] + col) * 2 : -1
  }

  value(row, col) {
    const at = this.field(row, col)
    if (at < 0) return ''
    const from = this.fields[at], end = this.fields[at + 1]
    return end > endMask
      ? this.source.slice(from + 1, (end & endMask) - 1).replaceAll('""', '"')
      : this.source.slice(from, end)
  }

  change(row, col, value) {
    if (this.value(row, col) === value) return null
    const at = this.field(row, col), size = this.rowSize(row)
    const previous = at < 0 ? this.field(row, size - 1) : at
    const end = this.fields[previous + 1]
    const to = end & endMask
    const from = at < 0 ? to : this.fields[at]
    const padding = at < 0 ? col - size + 1 : 0
    const quoted = at >= 0 && end > endMask
    const insert = wellFormed(value) && wellFormed(this.delimiter)
      ? engine.csv_edit(value, this.delimiter.charCodeAt(0), quoted, padding)
      : this.delimiter.repeat(padding) + (quoted || value.includes(this.delimiter) || /["\r\n]/.test(value)
        ? `"${value.replaceAll('"', '""')}"` : value)
    return { from, to, insert }
  }

  find(query) {
    const groups = []
    if (this.utf8 && wellFormed(query)) {
      const hits = engine.find_csv(this.source, this.delimiter.charCodeAt(0), query)
      for (let i = 0; i < hits.length;) {
        const row = hits[i++], col = hits[i++], count = hits[i++]
        groups.push({ row, col, offsets: hits.subarray(i, i + count) })
        i += count
      }
    } else {
      for (let row = 0; row < this.rowCount; row++) {
        for (let col = 0; col < this.rowSize(row); col++) {
          const positions = offsets(this.value(row, col), query)
          if (positions.length) groups.push({ row, col, offsets: positions })
        }
      }
    }
    return groups
  }
}
