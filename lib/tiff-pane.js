import { button, element } from './dom.js'
import { PageZoom } from './page-zoom.js'
import { ui } from './locale.js'
import { desktop, pathKey, pickDestination, writeParts } from './files.js'
import { tiffSource } from './tiff-source.js'
import {
  readPlane,
  measure,
  autoRange,
  paintPlane,
  imagejRoi,
  area,
  sourcePoint,
  sourceBox,
} from './tiff-measure.js'

const colors = [
  [255, 0, 0],
  [0, 255, 0],
  [0, 128, 255],
  [255, 0, 255],
  [0, 255, 255],
  [255, 255, 0],
  [255, 255, 255],
]
const bounded = (n, max) => Math.max(0, Math.min(max - 1, Math.trunc(n) || 0))
const fmt = (n) =>
  n == null
    ? '—'
    : Number.isFinite(n) && !Number.isSafeInteger(n)
      ? String(Number(n.toPrecision(9)))
      : String(n)
const diagnostics = new Map([
  ['Plane missing or stored in a companion OME-TIFF', '原件未包含此平面，可能位于 OME-TIFF 伴随文件中。'],
  ['Unsupported TIFF sample format or bit depth', '当前不支持该 TIFF 采样类型或位深。'],
  ['TIFF page exceeds the preview size limit', '此 TIFF 平面超过当前预览尺寸上限。'],
  ['OME metadata disagrees with TIFF pixel layout', 'OME 标注与 TIFF 像素布局不一致。'],
  ['ImageJ stack dimensions disagree with image count', 'ImageJ 维度与堆栈平面数量不一致。'],
])
function diagnostic(e) {
  const reason = String(e.message ?? e)
  return diagnostics.get(reason) ?? reason
}
function inputNumber(label) {
  const field = element('input', 'page-field')
  field.type = 'number'
  field.min = '1'
  field.step = '1'
  field.setAttribute('aria-label', label)
  field.onkeydown = (e) => {
    if (e.key === 'Enter') field.blur()
  }
  return field
}
export class TiffPane {
  mode = 'read'
  details = 'TIFF · 只读'
  pos = { series: 0, c: 0, z: 0, t: 0 }
  words = []
  windows = new Map()
  revision = 0

  static async open(tab, notify, attach) {
    const pane = new TiffPane(tab, notify)
    attach(pane)
    try {
      pane.reader = tiffSource(tab.source)
      const info = await pane.reader.open()
      if (pane.disposed) return false
      pane.info = info
      pane.seriesSelect.replaceChildren(
        ...info.series.map((s, i) => new Option(s.name || `#${i + 1}`, String(i)))
      )
      pane.seriesSelect.parentElement.hidden = info.series.length < 2
      pane.selectSeries(0)
      await pane.show()
      return !pane.disposed && !pane.failed
    } catch (e) {
      if (!pane.disposed) {
        pane.failed = true
        pane.notice.hidden = false
        pane.notice.textContent = `无法打开 TIFF：${diagnostic(e)}`
        pane.reader?.close()
        notify()
      }
      return false
    }
  }
  constructor(tab, notify) {
    this.tab = tab
    this.notify = notify
    this.dom = element('section', 'tiff-pane')
    this.nav = element('div', 'word-nav tiff-nav')
    this.nav.hidden = true
    this.scroll = element('div', 'tiff-scroll')
    this.scroll.tabIndex = 0
    this.prev = button('上一页', () => this.turn(this.page - 1))
    this.next = button('下一页', () => this.turn(this.page + 1))
    this.field = inputNumber('跳到 TIFF 页')
    this.total = element('span')
    this.field.onchange = () => this.turn(this.field.valueAsNumber - 1)
    this.nav.append(this.prev, this.field, this.total, this.next)
    const label = (container, source, node) => {
      const wrap = element('label'),
        text = element('span')
      wrap.append(text, node)
      container.append(wrap)
      this.words.push([text, source, node])
      return node
    }
    this.seriesSelect = label(this.nav, '序列', element('select'))
    this.seriesSelect.onchange = () => {
      this.selectSeries(Number(this.seriesSelect.value))
      this.show()
    }
    this.axes = {}
    for (const key of ['c', 'z', 't']) {
      const axis = key === 'c' ? element('select') : inputNumber(key.toUpperCase())
      this.axes[key] = label(this.nav, key.toUpperCase(), axis)
      axis.onchange = () => {
        this.pos[key] = bounded(Number(axis.value) - 1, this.series[key])
        this.updateNav()
        this.show()
      }
    }
    this.zoom = new PageZoom(this.scroll, true, (p) => this.layout(p))
    this.nav.append(this.zoom.select)
    this.tools = element('div', 'tiff-tools')
    this.tools.hidden = true
    this.low = label(this.tools, '显示下限', element('input'))
    this.high = label(this.tools, '显示上限', element('input'))
    for (const field of [this.low, this.high]) {
      field.type = 'number'
      field.step = 'any'
      field.onchange = () => this.changeRange()
      field.onkeydown = (e) => {
        if (e.key === 'Enter') field.blur()
      }
    }
    const tool = (name, action) => {
      const b = button('', action)
      this.words.push([b, name])
      this.tools.append(b)
      return b
    }
    tool('自动对比度', () => {
      this.windows.set(this.channelKey(), (this.frame.auto ??= autoRange(this.frame)))
      this.repaint()
    })
    this.overlayChannels = tool('通道叠加', () => {
      this.composite = !this.composite
      this.show()
    })
    this.overlayChannels.setAttribute('aria-pressed', 'false')
    this.roiButton = tool('矩形 ROI', () => {
      this.roiMode = !this.roiMode
      this.refreshTools()
    })
    this.roiButton.setAttribute('aria-pressed', 'false')
    this.clear = tool('清除选区', () => {
      this.box = null
      this.updateROI()
    })
    this.export = tool('导出 ROI', () => this.exportROI())
    this.canvas = element('canvas')
    this.canvas.setAttribute('role', 'img')
    this.canvas.setAttribute('aria-label', 'TIFF 图片预览')
    this.surface = element('div', 'tiff-image')
    this.surface.hidden = true
    this.surface.append(this.canvas)
    this.mark = element('div', 'tiff-roi')
    this.mark.hidden = true
    this.surface.append(this.mark)
    this.notice = element('p', 'notice', '正在读取 TIFF…')
    this.notice.setAttribute('role', 'status')
    this.readouts = element('div', 'tiff-readouts')
    this.readouts.hidden = true
    this.cal = element('span')
    this.pixel = element('span')
    this.result = element('span')
    this.result.setAttribute('role', 'status')
    this.readouts.append(this.cal, this.pixel, this.result)
    this.scroll.append(this.notice, this.surface)
    this.dom.append(this.nav, this.tools, this.scroll, this.readouts)
    this.scroll.onkeydown = (e) => {
      if (e.target === this.scroll && ['ArrowLeft', 'ArrowRight'].includes(e.key)) {
        e.preventDefault()
        this.turn(this.page + (e.key === 'ArrowLeft' ? -1 : 1))
      }
    }
    this.scroll.addEventListener(
      'scroll',
      () => {
        this.surfaceRect = null
        if (this.visible !== false && !this.surface.hidden) {
          this.lastScroll = [this.scroll.scrollLeft, this.scroll.scrollTop]
          if (!this.drawTick)
            this.drawTick = requestAnimationFrame(() => {
              this.drawTick = 0
              this.drawView()
            })
        }
      },
      { passive: true }
    )
    this.installPointer()
    this.resize = new ResizeObserver(() => this.layout())
    this.resize.observe(this.scroll)
    this.localize()
  }
  get series() {
    return this.info?.series[this.pos.series]
  }
  get page() {
    const { c, z, t } = this.pos
    return c + this.series.c * (z + this.series.z * t)
  }
  get count() {
    const s = this.series
    return s.c * s.z * s.t
  }
  get location() {
    return this.series ? `第 ${this.page + 1} / ${this.count} 页` : ''
  }
  selectSeries(n) {
    this.pos = { series: n, c: 0, z: 0, t: 0 }
    this.box = null
    this.composite = false
    const s = this.series
    this.axes.c.replaceChildren(
      ...Array.from(
        { length: s.c },
        (_, i) => new Option(s.channels[i]?.name || String(i + 1), String(i + 1))
      )
    )
    this.seriesSelect.value = String(n)
    this.nav.hidden = false
    this.resumeScroll = null
    this.lastScroll = null
    this.updateNav()
  }
  updateNav() {
    const science = this.info.format !== 'TIFF',
      s = this.series
    for (const [key, node] of Object.entries(this.axes)) {
      node.parentElement.hidden = !science || s[key] === 1
      node.value = String(this.pos[key] + 1)
      if (key !== 'c') node.max = s[key]
    }
    for (const el of [this.prev, this.next, this.field, this.total]) el.hidden = science && this.count > 1
    this.field.max = this.count
    this.field.value = this.page + 1
    this.total.textContent = `/ ${this.count} 页`
    this.prev.disabled = this.page === 0
    this.next.disabled = this.page + 1 === this.count
  }
  turn(index) {
    if (!this.series) return
    const n = bounded(index, this.count),
      { c, z } = this.series
    this.pos.c = n % c
    this.pos.z = Math.floor(n / c) % z
    this.pos.t = Math.floor(n / (c * z))
    this.updateNav()
    return this.show()
  }
  channelKey(c = this.pos.c) {
    return `${this.pos.series}/${c}`
  }
  show() {
    if (this.visible === false) return
    ++this.revision
    this.frame = null
    this.anchor = null
    this.result.textContent = this.pixel.textContent = ''
    this.surface.hidden = true
    this.canvas.hidden = true
    this.tools.hidden = this.readouts.hidden = true
    this.notice.hidden = false
    this.notice.textContent = '正在读取 TIFF…'
    this.notify()
    if (!this.loading)
      this.loading = this.loadLatest().finally(() => {
        this.loading = null
      })
    return this.loading
  }
  async loadLatest() {
    let token
    do {
      token = this.revision
      const { series, c, z, t } = this.pos
      try {
        const plane = readPlane(await this.reader.plane(series, c, z, t))
        if (this.disposed || token !== this.revision) continue
        this.frame = plane
        this.others = null
        if (this.composite && plane.samples && this.series.c > 1) {
          try {
            const others = new Uint8ClampedArray(plane.w * plane.h * 4)
            const channels = []
            for (let ch = 0; ch < this.series.c; ch++) if (ch !== c) channels.push(ch)
            const packets = await Promise.all(channels.map((ch) => this.reader.plane(series, ch, z, t)))
            if (this.disposed || token !== this.revision) continue
            for (let idx = 0; idx < channels.length; idx++) {
              const ch = channels[idx]
              const o = readPlane(packets[idx])
              if (!o.samples || o.w !== plane.w || o.h !== plane.h) throw Error('Incompatible channel planes')
              paintPlane(
                o,
                this.windows.get(this.channelKey(ch)) ?? this.series.display ?? autoRange(o),
                this.color(ch),
                others
              )
            }
            this.others = others
          } catch (e) {
            if (this.disposed || token !== this.revision) continue
            this.composite = false
            this.tab.message = `${ui('通道叠加')} · ${ui(e.message ?? String(e))}`
          }
        }
        this.failed = false
        this.notice.hidden = true
        this.surface.hidden = this.canvas.hidden = false
        this.tools.hidden = !plane.samples
        this.readouts.hidden = false
        if (this.box && (this.box.x + this.box.w > plane.w || this.box.y + this.box.h > plane.h))
          this.box = null
        this.details = `${plane.w} × ${plane.h} · ${plane.format} · 只读`
        this.repaint()
        this.updateROI()
        this.calibrate()
        if (this.resumeScroll) {
          this.scroll.scrollTo(...this.resumeScroll)
          this.resumeScroll = null
        }
      } catch (e) {
        if (!this.disposed && token === this.revision) {
          this.frame = null
          this.others = null
          this.notice.hidden = false
          this.surface.hidden = this.canvas.hidden = this.tools.hidden = this.readouts.hidden = true
          this.canvas.width = this.canvas.height = 0
          this.failed = this.count === 1 && this.info.series.length === 1
          this.notice.textContent = `无法预览此页：${diagnostic(e)}`
          this.details = 'TIFF · 只读'
          this.composite = false
        }
      }
      if (!this.disposed) this.notify()
    } while (!this.disposed && this.visible !== false && token !== this.revision)
  }
  color(ch) {
    return this.series.channels[ch]?.color ?? colors[ch % colors.length]
  }
  repaint() {
    const f = this.frame
    if (!f) return
    this.paintKey = null
    if (f.samples) {
      this.currentRange =
        this.windows.get(this.channelKey()) ?? this.series.display ?? (f.auto ??= autoRange(f))
      this.low.value = this.currentRange[0]
      this.high.value = this.currentRange[1]
      this.refreshTools()
    }
    this.layout()
  }
  drawView() {
    const f = this.frame
    if (!f || this.surface.hidden || !this.scroll.clientWidth) return
    let region
    if (f.w * f.h > 1024 * 1024 || f.w > 4096 || f.h > 4096) {
      const image = this.surface.getBoundingClientRect(),
        port = this.scroll.getBoundingClientRect(),
        scale = image.width / f.w
      if (!scale) return
      const x = Math.max(0, Math.floor((port.left - image.left - 8) / scale)),
        y = Math.max(0, Math.floor((port.top - image.top - 8) / scale))
      const w = Math.min(f.w, Math.ceil((port.left + this.scroll.clientWidth - image.left + 8) / scale)) - x
      const h = Math.min(f.h, Math.ceil((port.top + this.scroll.clientHeight - image.top + 8) / scale)) - y
      if (w <= 0 || h <= 0) return
      const resolution = Math.min(
        1,
        scale * (devicePixelRatio || 1),
        Math.sqrt((2 * 1024 * 1024) / (w * h)),
        4096 / w,
        4096 / h
      )
      region = {
        x,
        y,
        w,
        h,
        dw: Math.max(1, Math.floor(w * resolution)),
        dh: Math.max(1, Math.floor(h * resolution)),
      }
    }
    const { x = 0, y = 0, w = f.w, h = f.h, dw = w, dh = h } = region ?? {}
    const key = [x, y, w, h, dw, dh].join('/')
    if (this.paintKey === key) return
    const canvas = this.canvas
    if (canvas.width !== dw) canvas.width = dw
    if (canvas.height !== dh) canvas.height = dh
    Object.assign(canvas.style, {
      left: `${(100 * x) / f.w}%`,
      top: `${(100 * y) / f.h}%`,
      width: `${(100 * w) / f.w}%`,
      height: `${(100 * h) / f.h}%`,
    })
    const needed = dw * dh * 4
    let into = null
    if (f.samples || region) {
      if (!this.paintImageData || this.paintImageData.width !== dw || this.paintImageData.height !== dh) {
        this.paintImageData = new ImageData(new Uint8ClampedArray(needed), dw, dh)
      }
      into = this.paintImageData.data
    }
    const pixels = paintPlane(
      f,
      this.currentRange,
      this.others ? this.color(this.pos.c) : null,
      into,
      region,
      this.others
    )
    const imageData = into ? this.paintImageData : new ImageData(pixels, dw, dh)
    ;(this.ctx2d ??= canvas.getContext('2d', { alpha: false })).putImageData(imageData, 0, 0)
    this.paintKey = key
  }
  printTo(root) {
    const f = this.frame
    if (!f || this.canvas.hidden) return
    const scale = Math.min(1, 8192 / Math.max(f.w,f.h), Math.sqrt(6_000_000 / (f.w*f.h)))
    const dw = Math.max(1, Math.round(f.w*scale)), dh = Math.max(1, Math.round(f.h*scale))
    const pixels = paintPlane(f, this.currentRange, this.others ? this.color(this.pos.c) : null,
      null, {x:0, y:0, w:f.w, h:f.h, dw, dh}, this.others)
    const canvas = element('canvas')
    canvas.width = dw; canvas.height = dh
    canvas.getContext('2d').putImageData(new ImageData(pixels,dw,dh),0,0)
    root.append(canvas)
  }
  changeRange() {
    const lo = this.low.valueAsNumber,
      hi = this.high.valueAsNumber
    if (Number.isFinite(lo) && Number.isFinite(hi) && hi > lo) this.windows.set(this.channelKey(), [lo, hi])
    this.repaint()
  }
  refreshTools() {
    this.roiButton.setAttribute('aria-pressed', String(!!this.roiMode))
    this.surface.classList.toggle('selecting', !!this.roiMode)
    this.overlayChannels.hidden = this.series.c < 2
    this.overlayChannels.setAttribute('aria-pressed', String(!!this.composite))
    this.clear.disabled = this.export.disabled = !this.box
  }
  calibrate() {
    if (!this.frame) return
    const { x, y, z, time } = this.series.calibration
    const [a, b] = this.frame.swapped ? [y, x] : [x, y]
    const position = this.series.positions?.[this.page]
    const item = (label, v) => (v ? `${label} ${fmt(v.value)} ${v.unit}` : '')
    this.cal.textContent = [
      this.info.format,
      item('ΔX', a),
      item('ΔY', b),
      item('ΔZ', z),
      item('ΔT', time),
      item('Z', position?.z),
      item('T', position?.time),
    ]
      .filter(Boolean)
      .join(' · ')
  }
  point(e) {
    const r = (this.surfaceRect ??= this.surface.getBoundingClientRect())
    return {
      x: bounded(((e.clientX - r.left) / r.width) * this.frame.w, this.frame.w),
      y: bounded(((e.clientY - r.top) / r.height) * this.frame.h, this.frame.h),
    }
  }
  installPointer() {
    this.canvas.onpointerdown = (e) => {
      if (!this.roiMode || !this.frame?.samples || !e.isPrimary || e.button !== 0) return
      e.preventDefault()
      this.surfaceRect = this.surface.getBoundingClientRect()
      this.canvas.setPointerCapture(e.pointerId)
      this.anchor = this.point(e)
      this.dragROI(this.anchor)
    }
    this.canvas.onpointermove = (e) => {
      if (!this.frame?.samples || !e.isPrimary) return
      const p = this.point(e)
      if (this.anchor) this.dragROI(p)
      this.pendingPixel = p
      if (!this.pointerFrame) {
        this.pointerFrame = requestAnimationFrame(() => {
          this.pointerFrame = 0
          const pt = this.pendingPixel
          if (!pt || !this.frame?.samples) return
          const [x, y] = sourcePoint(this.frame, pt.x, pt.y)
          this.pixel.textContent = `X ${x} · Y ${y} · ${ui('原始灰度')} ${String(this.frame.samples[pt.y * this.frame.w + pt.x])}`
        })
      }
    }
    this.canvas.onpointerup = (e) => {
      if (this.anchor) {
        this.dragROI(this.point(e))
        this.anchor = null
        this.updateROI()
      }
    }
    this.canvas.onlostpointercapture = () => {
      if (this.anchor) {
        this.anchor = null
        this.updateROI()
      }
    }
    this.canvas.onpointerleave = () => {
      this.pendingPixel = null
      cancelAnimationFrame(this.pointerFrame)
      this.pointerFrame = 0
      if (!this.anchor) this.pixel.textContent = ''
    }
  }
  dragROI(p) {
    const a = this.anchor
    this.box = {
      x: Math.min(a.x, p.x),
      y: Math.min(a.y, p.y),
      w: Math.abs(a.x - p.x) + 1,
      h: Math.abs(a.y - p.y) + 1,
    }
    this.markROI()
    this.result.textContent = `ROI ${this.box.w} × ${this.box.h} px`
  }
  markROI() {
    const f = this.frame,
      b = this.box
    this.mark.hidden = !b || !f?.samples
    if (this.mark.hidden) return
    Object.assign(this.mark.style, {
      left: `${(100 * b.x) / f.w}%`,
      top: `${(100 * b.y) / f.h}%`,
      width: `${(100 * b.w) / f.w}%`,
      height: `${(100 * b.h) / f.h}%`,
    })
  }
  updateROI() {
    this.markROI()
    this.result.textContent = ''
    if (!this.frame?.samples) return
    this.refreshTools()
    if (!this.box) return
    const b = this.box,
      r = measure(this.frame, b),
      [a, unit] = area(this.series.calibration, b, this.frame.swapped)
    this.result.textContent = `ROI ${b.w} × ${b.h} · ${ui('有效像素')} ${r.count}/${b.w * b.h} · ${ui('均值')} ${fmt(r.mean)} · ${ui('最小值')} ${fmt(r.min)} · ${ui('最大值')} ${fmt(r.max)} · ${ui('面积')} ${fmt(a)} ${unit}`
  }
  async write(name, parts, ext) {
    try {
      const dest = desktop
        ? await pickDestination(name, [{ name: ext.toUpperCase(), extensions: [ext] }])
        : undefined
      if (desktop && !dest) return
      if (dest && this.tab.path && pathKey(dest) === pathKey(this.tab.path))
        throw Error('请选择与原件不同的位置。')
      await writeParts(parts, this.tab.source, name, dest)
      if (!this.disposed) {
        this.tab.message = desktop ? '已保存' : '已发起下载'
        this.notify()
      }
    } catch (e) {
      if (!this.disposed) {
        this.tab.message = String(e.message ?? e)
        this.notify()
      }
    }
  }
  saveCopy() {
    const name = this.tab.name.replace(/((?:\.ome)?\.[^.]+)$/i, '-copy$1')
    return this.write(name, [{ start: 0, end: this.tab.source.size }], this.tab.ext)
  }
  exportROI() {
    if (this.box && this.frame?.samples)
      return this.write(
        this.tab.name.replace(/\.[^.]+$/, '') + '.roi',
        [imagejRoi(sourceBox(this.frame, this.box), this.pos, this.info.format !== 'TIFF')],
        'roi'
      )
  }
  layout(point) {
    this.surfaceRect = null
    if (this.surface.hidden || !this.scroll.clientWidth) return
    const { w, h } = this.frame
    const fit = this.scroll.clientWidth / w
    const scale = (this.zoom.actual =
      Number(this.zoom.select.value) ||
      (this.zoom.select.value === 'page' ? Math.min(fit, this.scroll.clientHeight / h) : fit))
    this.surface.style.width = `${w * scale}px`
    this.surface.style.height = `${h * scale}px`
    if (point) this.scroll.scrollTo(point.left, point.top)
    this.drawView()
  }
  localize() {
    for (const [node, s, control] of this.words) {
      node.textContent = ui(s)
      control?.setAttribute('aria-label', ui(s))
    }
    if (this.frame) {
      this.pixel.textContent = ''
      this.updateROI()
      this.calibrate()
    }
  }
  setVisible(visible) {
    if (this.visible === visible) return
    cancelAnimationFrame(this.resumeFrame)
    clearTimeout(this.workerTimer)
    const wasHidden = this.visible === false
    this.visible = visible
    if (!visible) {
      ++this.revision
      this.anchor = null
      this.pendingPixel = null
      cancelAnimationFrame(this.pointerFrame)
      this.pointerFrame = 0
      this.surfaceRect = null
      this.frame = this.others = this.paintImageData = null
      this.surface.hidden = this.canvas.hidden = true
      this.canvas.width = this.canvas.height = 0
      this.resumeScroll = this.lastScroll
      if (this.reader?.idle)
        this.workerTimer = setTimeout(() => {
          if (this.visible === false && !this.disposed) this.reader.idle()
        }, 15000)
    } else if (wasHidden && this.series)
      this.resumeFrame = requestAnimationFrame(() => {
        if (!this.disposed && this.visible) void this.show()
      })
  }
  applyPreferences(key) {
    if (key === 'language') this.localize()
  }
  activate() {
    this.scroll.focus({ preventScroll: true })
  }
  flush() {}
  destroy() {
    this.disposed = true
    cancelAnimationFrame(this.drawTick)
    cancelAnimationFrame(this.resumeFrame)
    cancelAnimationFrame(this.pointerFrame)
    this.frame = this.others = this.paintImageData = null
    clearTimeout(this.workerTimer)
    this.resize.disconnect()
    this.reader?.close()
    this.canvas.width = this.canvas.height = 0
  }
}
