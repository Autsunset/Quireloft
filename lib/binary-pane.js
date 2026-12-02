import { button, element } from './dom.js'

export const imageTypes = { png: 'image/png', apng: 'image/apng', jpg: 'image/jpeg', jpeg: 'image/jpeg', jpe: 'image/jpeg', jfif: 'image/jpeg', gif: 'image/gif', webp: 'image/webp', bmp: 'image/bmp', dib: 'image/bmp', ico: 'image/x-icon', cur: 'image/x-icon', avif: 'image/avif', tif: 'image/tiff', tiff: 'image/tiff', btf: 'image/tiff', tf8: 'image/tiff', tf2: 'image/tiff' }
export const mediaTypes = { mp3: 'audio/mpeg', wav: 'audio/wav', flac: 'audio/flac', aac: 'audio/aac', m4a: 'audio/mp4', ogg: 'audio/ogg', opus: 'audio/ogg', mp4: 'video/mp4', webm: 'video/webm', m4v: 'video/mp4', ogv: 'video/ogg', mov: 'video/quicktime' }
const pageSize = 512
export const isImage = ext => Object.hasOwn(imageTypes, ext)

export class BinaryPane {
  mode = 'read'
  details = '十六进制 · 只读'
  page = 0

  constructor(tab, notify) {
    this.tab = tab
    this.notify = notify
    this.dom = element('section', 'binary-pane')
    this.count = Math.max(1, Math.ceil(tab.source.size / pageSize))
  }

  async init(hexOnly = false) {
    const { source, name, ext } = this.tab
    if (!hexOnly && Object.hasOwn(mediaTypes, ext)) {
      const type = mediaTypes[ext], player = element(type.startsWith('audio') ? 'audio' : 'video', 'local-media')
      if (player.canPlayType(type)) {
        const blob = await this.blob(type)
        if (this.disposed) return
        player.controls = true
        player.preload = 'metadata'
        this.url = URL.createObjectURL(blob)
        player.src = this.url
        player.onerror = () => { if (!this.disposed) this.dom.replaceChildren(element('p', 'notice', '当前系统无法解码这份媒体文件。')) }
        this.dom.append(player)
        this.details = `${ext.toUpperCase()} · 媒体播放`
        this.notify(); return
      }
    }
    if (!hexOnly && isImage(ext)) {
      let blob = await this.blob(imageTypes[ext])
      if (ext === 'dib' || ext === 'cur') blob = await bitmapFile(blob, ext)
      if (this.disposed) return
      this.url = URL.createObjectURL(blob)
      const image = element('img', 'local-image')
      image.alt = name
      image.src = this.url
      try {
        await image.decode()
        if (!this.disposed) {
          this.details = `${image.naturalWidth} × ${image.naturalHeight} · 只读`
          this.dom.append(image)
          this.image = image
          if (this.visible === false) image.removeAttribute('src')
          this.notify()
        }
        return
      } catch { URL.revokeObjectURL(this.url); this.url = null }
    }
    if (this.disposed) return
    const nav = element('div', 'page-bar')
    this.prev = button('上一页', () => this.turn(this.page - 1))
    this.next = button('下一页', () => this.turn(this.page + 1))
    this.field = element('input', 'page-field')
    this.field.type = 'number'
    this.field.min = 1
    this.field.max = this.count
    this.field.setAttribute('aria-label', '跳到字节页')
    this.field.onchange = () => this.turn(this.field.valueAsNumber - 1)
    nav.append(element('span', '', '文件字节'), this.prev, this.field, element('span', '', `/ ${this.count} 页`), this.next)
    this.bytes = element('pre')
    this.dom.append(nav, this.bytes)
    await this.turn(0, true)
  }

  async blob(type) {
    const { source } = this.tab
    if (source.file) return source.file.slice(0, source.size, type)
    const pieces = []
    for (let i = 0; i < source.size && !this.disposed; i += 1024 * 1024) {
      pieces.push(new Blob([await source.read(i, Math.min(i + 1024 * 1024, source.size))]))
    }
    return new Blob(pieces, { type })
  }

  async turn(index, initial = false) {
    this.page = Math.min(this.count - 1, Math.max(0, Math.trunc(index) || 0))
    this.field.value = this.page + 1
    this.prev.disabled = this.page === 0
    this.next.disabled = this.page === this.count - 1
    const page = this.page, start = page * pageSize, source = this.tab.source
    try {
      const bytes = await source.read(start, Math.min(start + pageSize, source.size))
      if (this.disposed || page !== this.page) return
      const lines = []
      for (let i = 0; i < bytes.length; i += 16) {
        const row = bytes.subarray(i, i + 16)
        const hex = Array.from(row, n => n.toString(16).padStart(2, '0')).join(' ')
        const ascii = Array.from(row, n => n >= 32 && n < 127 ? String.fromCharCode(n) : '.').join('')
        lines.push(`${(start + i).toString(16).padStart(8, '0')}   ${hex.padEnd(47)}   ${ascii}`)
      }
      this.bytes.textContent = lines.join('\n')
      this.bytes.scrollTop = 0
    } catch (error) {
      if (initial) throw error
      if (!this.disposed && this.page === page) this.bytes.textContent = `无法读取：${error.message ?? error}`
    }
  }

  setVisible(visible) {
    if (this.visible === visible) return
    this.visible = visible
    clearTimeout(this.imageTimer)
    if (!this.image) return
    if (visible) {
      if (!this.image.hasAttribute('src')) this.image.src = this.url
    } else this.imageTimer = setTimeout(() => this.image.removeAttribute('src'), 1000)
  }
  flush() {}
  destroy() {
    clearTimeout(this.imageTimer)
    this.disposed = true
    if (this.url) URL.revokeObjectURL(this.url)
  }
}

async function bitmapFile(blob, ext) {
  const bytes = new Uint8Array(await blob.slice(0, 56).arrayBuffer())
  if (ext === 'cur' && bytes[2] === 2) {
    // ICO and CUR share their raster directory. ICO readers ignore the cursor hotspot.
    return new Blob([bytes.slice(0, 2), Uint8Array.of(1), blob.slice(3)], { type: 'image/x-icon' })
  }
  if (ext !== 'dib' || bytes.length < 12 || bytes[0] === 0x42) return blob
  const d = new DataView(bytes.buffer), size = d.getUint32(0, true)
  if (size !== 12 && (size < 40 || bytes.length < 40)) return blob
  const bits = d.getUint16(size === 12 ? 10 : 14, true)
  const palette = (size === 12 ? 0 : d.getUint32(32, true)) || (bits <= 8 ? 2 ** bits : 0)
  const masks = size === 40 && d.getUint32(16, true) === 3 ? 12 : 0
  const head = new Uint8Array(14), view = new DataView(head.buffer)
  head.set([66, 77]); view.setUint32(2, blob.size + 14, true)
  view.setUint32(10, 14 + size + masks + palette * (size === 12 ? 3 : 4), true)
  return new Blob([head, blob], { type: 'image/bmp' })
}
