import { DocumentWorker } from './document-worker.js'
import { button, element } from './preview.js'
import { PageZoom } from './page-zoom.js'

export class TiffPane {
  mode = 'read'
  details = 'TIFF · 只读'
  page = 0

  static async open(tab, notify, attach) {
    const pane = new TiffPane(notify)
    attach(pane)
    try {
      if (tab.source.size > 256 * 1024 * 1024) throw Error('TIFF 文件超过 256 MiB 预览上限。')
      pane.worker = new DocumentWorker(new Worker(new URL('./tiff-worker.js', import.meta.url), { type: 'module' }), 'TIFF')
      pane.count = await pane.worker.open(tab.source)
      if (pane.disposed) return false
      pane.field.max = pane.count
      pane.total.textContent = `/ ${pane.count} 页`
      pane.nav.hidden = false
      await pane.turn(0)
      return !pane.disposed && !pane.failed
    } catch (error) {
      if (!pane.disposed) {
        pane.failed = true
        pane.notice.textContent = `无法打开 TIFF：${error.message ?? error}`
        pane.worker?.close()
        notify()
      }
      return false
    }
  }

  constructor(notify) {
    this.notify = notify
    this.dom = element('section', 'tiff-pane')
    this.nav = element('div', 'word-nav')
    this.nav.hidden = true
    this.prev = button('上一页', () => this.turn(this.page - 1))
    this.next = button('下一页', () => this.turn(this.page + 1))
    this.field = element('input', 'page-field')
    this.field.type = 'number'
    this.field.min = '1'
    this.field.setAttribute('aria-label', '跳到 TIFF 页')
    this.field.onchange = () => this.turn(this.field.valueAsNumber - 1)
    this.field.onkeydown = e => { if (e.key === 'Enter') this.field.blur() }
    this.total = element('span')
    this.scroll = element('div', 'tiff-scroll')
    this.scroll.tabIndex = 0
    this.scroll.onkeydown = e => {
      if (e.key === 'ArrowLeft' || e.key === 'ArrowRight') {
        e.preventDefault()
        this.turn(this.page + (e.key === 'ArrowLeft' ? -1 : 1))
      }
    }
    this.zoom = new PageZoom(this.scroll, true, point => this.layout(point))
    this.nav.append(this.prev, this.field, this.total, this.next, this.zoom.select)
    this.canvas = element('canvas')
    this.canvas.hidden = true
    this.canvas.setAttribute('role', 'img')
    this.canvas.setAttribute('aria-label', 'TIFF 图片预览')
    this.notice = element('p', 'notice', '正在读取 TIFF…')
    this.notice.setAttribute('role', 'status')
    this.scroll.append(this.notice, this.canvas)
    this.dom.append(this.nav, this.scroll)
    this.resize = new ResizeObserver(() => this.layout())
    this.resize.observe(this.scroll)
  }

  async turn(index) {
    if (!this.count || this.disposed) return
    this.page = Math.min(this.count - 1, Math.max(0, Math.trunc(index) || 0))
    this.field.value = this.page + 1
    this.prev.disabled = !this.page
    this.next.disabled = this.page + 1 === this.count
    if (this.rendering) return
    this.rendering = true
    try {
      let requested
      do {
        requested = this.page
        this.canvas.hidden = true
        this.notice.hidden = false
        this.notice.textContent = '正在读取 TIFF…'
        this.notify()
        try {
          const { width, height, pixels } = await this.worker.call('render', [requested])
          if (this.disposed || requested !== this.page) continue
          this.canvas.width = width
          this.canvas.height = height
          const image = new ImageData(new Uint8ClampedArray(pixels.buffer, pixels.byteOffset, pixels.byteLength), width, height)
          this.canvas.getContext('2d').putImageData(image, 0, 0)
          this.notice.hidden = true
          this.canvas.hidden = false
          this.failed = false
          this.details = `${width} × ${height} · 只读`
          this.layout()
          this.scroll.scrollTo(0, 0)
        } catch (error) {
          if (!this.disposed && requested === this.page) {
            this.failed = this.count === 1
            this.notice.textContent = `无法预览此页：${error.message ?? error}`
            this.details = 'TIFF · 只读'
          }
        }
      } while (!this.disposed && this.page !== requested)
    } finally { this.rendering = false; if (!this.disposed) this.notify() }
  }

  get location() { return this.count ? `第 ${this.page + 1} / ${this.count} 页` : '' }
  layout(point) {
    if (this.canvas.hidden || !this.scroll.clientWidth) return
    const { width, height } = this.canvas
    const fit = this.scroll.clientWidth / width
    const scale = this.zoom.actual = Number(this.zoom.select.value) || (this.zoom.select.value === 'page' ? Math.min(fit, this.scroll.clientHeight / height) : fit)
    this.canvas.style.width = `${width * scale}px`
    this.canvas.style.height = `${height * scale}px`
    if (point) this.scroll.scrollTo(point.left, point.top)
  }
  activate() { this.scroll.focus({ preventScroll: true }) }
  flush() {}
  destroy() {
    this.disposed = true
    this.resize.disconnect()
    this.worker?.close()
    this.canvas.width = this.canvas.height = 0
  }
}
