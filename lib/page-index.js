const PAGE_BYTES = 64 * 1024
const MAX_PAGE_BYTES = 2 * PAGE_BYTES

// Finish pages on a line boundary when possible. Bound the memory needed to open
// a single very long line, keeping UTF-8 code points and CRLF pairs together.
export class PageIndex {
  offset = 0
  start = 0
  line = 1
  firstLine = 1
  previous = -1
  ending = ''
  mixed = false
  remaining = 0
  continued = false
  record = 1
  firstRecord = 1
  quoted = false
  recordStart = true
  quotedAtStart = false

  constructor(csv = false, encoding = 'utf-8') {
    this.csv = csv
    this.utf16 = encoding.startsWith('utf-16')
    this.little = encoding === 'utf-16le'
    this.encoding = encoding
  }

  sawEnding(ending) {
    if (!this.ending) this.ending = ending
    else if (this.ending !== ending) this.mixed = true
  }

  page(end, recordEnd) {
    const result = { start: this.start, end, firstLine: this.firstLine, continued: this.continued }
    if (this.csv) {
      Object.assign(result, { firstRecord:this.firstRecord, recordStart:this.recordStart, recordEnd, quotedAtStart:this.quotedAtStart })
      this.recordStart = recordEnd
      this.firstRecord = this.record
      this.quotedAtStart = this.quoted
    }
    this.start = end
    this.firstLine = this.line
    this.continued = this.previous !== 10 && this.previous !== 13
    return result
  }

  push(bytes) {
    const pages = []
    for (let i = 0; i < bytes.length; i++) {
      let byte = bytes[i], offset = this.offset + i
      let boundary = true
      if (this.utf16) {
        if (!(offset % 2)) { this.firstByte = byte; continue }
        byte = this.little ? this.firstByte | (byte << 8) : (this.firstByte << 8) | byte
        offset--
        boundary = byte < 0xdc00 || byte > 0xdfff
      } else if (this.encoding === 'utf-8' || this.encoding === 'utf-8-bom') {
        boundary = (byte & 0xc0) !== 0x80
      } else if (this.remaining) {
        boundary = false
        this.remaining = this.gbSecond && byte >= 0x30 && byte <= 0x39 ? 2 : this.remaining - 1
        this.gbSecond = false
      } else if (byte >= 0x80) {
        switch (this.encoding) {
          case 'gb18030': case 'gbk': case 'big5': case 'euc-kr':
            this.remaining = Number(byte >= 0x81 && byte <= 0xfe)
            // WHATWG GBK shares the GB18030 decoder.
            this.gbSecond = this.remaining && (this.encoding === 'gb18030' || this.encoding === 'gbk')
            break
          case 'shift_jis':
            this.remaining = Number((byte >= 0x81 && byte <= 0x9f) || (byte >= 0xe0 && byte <= 0xfc))
            break
          case 'euc-jp': this.remaining = byte === 0x8f ? 2 : 1; break
        }
      }
      const length = offset - this.start
      if (length >= PAGE_BYTES && !(this.previous === 13 && byte === 10)) {
        const afterNewline = this.previous === 10 || this.previous === 13
        const recordEnd = afterNewline && !this.quoted
        if (recordEnd || (length >= MAX_PAGE_BYTES && boundary)) {
          pages.push(this.page(offset, recordEnd))
        }
      }
      if (this.previous === 13) this.sawEnding(byte === 10 ? '\r\n' : '\r')
      else if (byte === 10) this.sawEnding('\n')
      if (this.csv && byte === 34) this.quoted = !this.quoted
      if (byte === 13 || (byte === 10 && this.previous !== 13)) {
        this.line++
        if (this.csv && !this.quoted) this.record++
      }
      this.previous = byte
    }
    this.offset += bytes.length
    return pages
  }

  finish() {
    if (this.previous === 13) this.sawEnding('\r')
    if (!this.ending) this.ending = '\n'
    return this.page(this.offset, !this.quoted)
  }
}
