import { sourceExtensions } from './languages.js'
export const textExtensions = [...new Set(['txt', 'log', 'mmd', 'mermaid', ...sourceExtensions])]
export const codeExtensions = new Set(['c', 'h', 'cc', 'cpp', 'hpp', 'hh', 'cxx', 'hxx', 'c++', 'h++', 'inl', 'ipp', 'tpp', 'ixx', 'cppm', 'cu', 'cuh', 'ino'])
export const markdownExtensions = new Set(['md', 'markdown', 'mdown', 'mkd', 'mkdn'])
export const tableExtensions = new Set(['csv', 'tsv', 'tab'])
export const extensionOf = name => name.match(/\.([^.\\/]+)$/)?.[1].toLowerCase() ?? ''
export const fileName = path => path.split(/[\\/]/).pop()

export const encodings = {
  'utf-8': 'UTF-8', 'utf-8-bom': 'UTF-8 BOM', 'utf-16le': 'UTF-16 LE', 'utf-16be': 'UTF-16 BE',
  gb18030: '简体中文 (GB18030)', gbk: '简体中文 (GBK)', big5: '繁体中文 (Big5)',
  shift_jis: '日文 (Shift JIS)', 'euc-jp': '日文 (EUC-JP)', 'euc-kr': '韩文 (EUC-KR)',
  'windows-1252': '西欧 (Windows 1252)', macintosh: '西欧 (Mac Roman)',
  'windows-1250': '中欧 (Windows 1250)', 'windows-1251': '西里尔文 (Windows 1251)', 'koi8-r': '西里尔文 (KOI8-R)',
  'windows-1253': '希腊文 (Windows 1253)', 'windows-1254': '土耳其文 (Windows 1254)',
  'windows-1255': '希伯来文 (Windows 1255)', 'windows-1256': '阿拉伯文 (Windows 1256)',
  'windows-1257': '波罗的海文 (Windows 1257)', 'windows-1258': '越南文 (Windows 1258)', 'windows-874': '泰文 (Windows 874)',
}
export const shortEncoding = encoding => encodings[encoding]?.match(/\(([^)]+)\)/)?.[1] ?? encodings[encoding]
export const endings = { '\n': 'LF', '\r\n': 'CRLF', '\r': 'CR' }
export const codec = encoding => encoding === 'utf-8-bom' ? 'utf-8' : encoding

export function detectEncoding(bytes, complete = true) {
  if (bytes[0] === 0xef && bytes[1] === 0xbb && bytes[2] === 0xbf) return 'utf-8-bom'
  if (bytes[0] === 0xff && bytes[1] === 0xfe) return 'utf-16le'
  if (bytes[0] === 0xfe && bytes[1] === 0xff) return 'utf-16be'
  for (const encoding of ['utf-8', 'gb18030']) {
    try {
      new TextDecoder(encoding, { fatal: true }).decode(bytes, { stream: !complete })
      return encoding
    } catch { /* Try the next encoding for files without a signature. */ }
  }
  return 'utf-8'
}

export function decodeText(bytes, first = true, encoding = 'utf-8') {
  let text
  try {
    text = new TextDecoder(codec(encoding), { fatal: true, ignoreBOM: !first }).decode(bytes)
  } catch {
    throw Error(`文件含有无效的 ${codec(encoding).toUpperCase()} 字节，无法按此编码读取。`)
  }
  if (text.includes('\0')) throw Error('文件含有空字符，无法作为文本打开。')
  return text
}

export function textFormat(bytes, text, encoding = detectEncoding(bytes)) {
  const ending = text.match(/\r\n|\r|\n/)?.[0] ?? '\n'
  const mixed = ending === '\n' ? text.includes('\r') : ending === '\r' ? text.includes('\n') : /\r(?!\n)|(?<!\r)\n/.test(text)
  return { encoding, ending, mixed }
}

export function encodeString(text, encoding, first = true, legacyEncoder) {
  if (!Object.hasOwn(encodings, encoding)) throw Error('未知的文本编码。')
  if (!encoding.startsWith('utf-')) return legacyEncoder(text, encoding)
  if (encoding === 'utf-16le' || encoding === 'utf-16be') {
    const bytes = new Uint8Array((text.length + Number(first)) * 2)
    const view = new DataView(bytes.buffer), little = encoding === 'utf-16le'
    if (first) view.setUint16(0, 0xfeff, little)
    for (let i = 0, start = first ? 2 : 0; i < text.length; i++) view.setUint16(start + i * 2, text.charCodeAt(i), little)
    return bytes
  }
  return new TextEncoder().encode((first && encoding === 'utf-8-bom' ? '\uFEFF' : '') + text)
}

export function encodeDoc(doc, format, first = true, legacyEncoder, original = '') {
  let text
  if (format.mixed && original) {
    const separators = original.matchAll(/\r\n|\r|\n/g)
    text = doc.toString().replace(/\n/g, () => separators.next().value?.[0] ?? format.ending)
  } else text = doc.sliceString(0, doc.length, format.ending)
  return encodeString(text, format.encoding, first, legacyEncoder)
}

export function formatSize(bytes) {
  if (bytes < 1024) return `${bytes} B`
  if (bytes < 1024 ** 2) return `${Math.round(bytes / 1024)} KiB`
  return `${(bytes / 1024 ** 2).toFixed(1)} MiB`
}

export function columnName(index) {
  let result = ''
  for (let n = index + 1; n > 0; n = Math.floor((n - 1) / 26)) {
    result = String.fromCharCode(65 + (n - 1) % 26) + result
  }
  return result
}
