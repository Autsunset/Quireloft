import { LineIndex } from './engine/quireloft_text.js'

// A Rust page is [start, end, first line, first record, flags].
function pageAt(data, i, csv) {
  const [start, end, firstLine, firstRecord, flags] = data.subarray(i, i + 5)
  const page = { start, end, firstLine, continued: !!(flags & 1) }
  if (csv) Object.assign(page, {
    firstRecord, recordStart: !!(flags & 2), recordEnd: !!(flags & 4), quotedAtStart: !!(flags & 8),
  })
  return page
}

export class PageIndex {
  constructor(csv = false, encoding = 'utf-8') {
    this.csv = csv
    this.index = new LineIndex(csv, encoding)
  }
  get ending() { return this.index.ending }
  get mixed() { return this.index.mixed }
  get line() { return this.index.line }
  get record() { return this.index.record }
  push(bytes) {
    const data = this.index.push(bytes), pages = []
    for (let i = 0; i < data.length; i += 5) pages.push(pageAt(data, i, this.csv))
    return pages
  }
  finish() { return pageAt(this.index.finish(), 0, this.csv) }
  close() { this.index.free() }
}
