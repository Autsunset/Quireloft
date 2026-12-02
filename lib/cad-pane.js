import { message } from './locale.js'
import { DocumentWorker } from './document-worker.js'
import { button, element } from './dom.js'

import { CadScene, CadRenderer } from './cad-scene.js'

export class CadPane {
  mode = 'read'
  details = 'CAD · 只读'
  center = [0, 0]
  zoom = 1
  static async open(tab, notify, ready) {
    const pane = new CadPane(tab, notify)
    tab.message = `正在读取 ${tab.ext.toUpperCase()} 图纸…`
    ready(pane)
    let worker
    try {
      worker = pane.worker = new DocumentWorker(
        new Worker(new URL('./cad-worker.js', import.meta.url), { type: 'module' }),
        'CAD'
      )
      const drawing = await worker.open(tab.source, tab.ext)
      if (pane.disposed) return false
      pane.install(drawing)
      tab.message = ''
      notify()
      return true
    } catch (error) {
      if (!pane.disposed) {
        const reason = String(error.message ?? error)
        pane.failed = true
        tab.message = `「${tab.name}」打开失败：${reason}`
        pane.dom.replaceChildren(element('strong', '', '图纸未能打开'), element('p', '', reason))
        pane.dom.classList.add('cad-error')
        pane.notify()
      }
      return false
    } finally {
      worker?.close()
      pane.worker = null
    }
  }
  constructor(tab, notify) {
    this.tab = tab
    this.notify = notify
    this.dom = element('section', 'cad-pane')
    this.dom.append(element('p', 'notice', '正在读取图纸…'))
  }
  install(drawing) {
    this.canvas = element('canvas', 'cad-canvas')
    this.canvas.tabIndex = 0
    this.canvas.setAttribute('aria-label', message('{0} 图纸预览', this.tab.name))
    this.canvas.title = '拖动平移，滚轮缩放，双击适合图纸'
    this.ctx = this.canvas.getContext('2d', { alpha: false })
    if (!this.ctx) throw Error('当前窗口无法创建绘图画布。')
    this.scene = new CadScene(drawing, this.ctx)
    this.renderer = new CadRenderer(this.scene)
    this.details = `${this.tab.ext.toUpperCase()} · ${drawing.version} · 只读`
    const omitted = drawing.skipped
    this.strategy = omitted ? `${omitted} 个图元未显示` : ''
    if (!this.scene.root.items.length) {
      this.dom.replaceChildren(
        element('p', 'notice', omitted ? '模型空间中的图元暂不支持预览。' : '模型空间没有可显示的图形。')
      )
      this.notify()
      return
    }
    this.bounds = this.scene.bounds
    const nav = element('div', 'page-bar'),
      fit = button('适合图纸', () => this.fit())
    this.percent = element('span', 'cad-percent')
    const minus = button('−', () => this.scaleBy(1 / 1.25), '缩小图纸'),
      plus = button('+', () => this.scaleBy(1.25), '放大图纸')
    minus.setAttribute('aria-label', minus.title)
    plus.setAttribute('aria-label', plus.title)
    this.background = element('select', 'cad-background')
    this.background.setAttribute('aria-label', '图纸背景')
    for (const [value, label] of [['auto', '跟随主题'], ['light', '白色'], ['dark', '黑色']]) {
      const option = element('option', '', label)
      option.value = value
      this.background.append(option)
    }
    this.background.onchange = () => this.queue()
    nav.append(fit, minus, this.percent, plus, element('span', '', '图纸背景'), this.background)
    const stage = element('div', 'cad-stage')
    stage.append(this.canvas)
    this.dom.replaceChildren(nav, stage)
    this.canvas.onwheel = (e) => {
      e.preventDefault()
      this.scaleBy(
        Math.exp(-e.deltaY * (e.deltaMode === 1 ? 16 : e.deltaMode === 2 ? this.height : 1) * 0.0018),
        e.offsetX,
        e.offsetY
      )
    }
    this.canvas.ondblclick = () => this.fit()
    this.canvas.onpointerdown = (e) => {
      if (!e.isPrimary || (e.button !== 0 && e.button !== 1)) return
      e.preventDefault()
      this.canvas.focus({ preventScroll: true })
      this.canvas.setPointerCapture(e.pointerId)
      const [x, y] = this.center,
        sx = e.clientX,
        sy = e.clientY,
        scale = this.scale
      this.canvas.onpointermove = (m) => {
        if (m.pointerId === e.pointerId) {
          this.center = [x - (m.clientX - sx) / scale, y + (m.clientY - sy) / scale]
          this.queue()
        }
      }
      this.canvas.classList.add('panning')
    }
    this.canvas.onlostpointercapture = () => {
      this.canvas.onpointermove = null
      this.canvas.classList.remove('panning')
    }
    this.canvas.onkeydown = (e) => {
      if (e.ctrlKey || e.metaKey || e.altKey) return
      const moves = { ArrowLeft: [-1, 0], ArrowRight: [1, 0], ArrowDown: [0, -1], ArrowUp: [0, 1] }
      if (moves[e.key]) this.center = this.center.map((v, i) => v + (moves[e.key][i] * 48) / this.scale)
      else if (e.key === 'Home') this.fit()
      else if (['+', '=', '-'].includes(e.key)) this.scaleBy(e.key === '-' ? 1 / 1.25 : 1.25)
      else return
      e.preventDefault()
      this.queue()
    }
    this.observer = new ResizeObserver(() => this.queue())
    this.observer.observe(stage)
    this.fit()
    this.findBar?.invalidate()
    this.notify()
  }
  fit() {
    if (!this.bounds) return
    const [x, y, X, Y] = this.bounds
    this.center = [(x + X) / 2, (y + Y) / 2]
    this.zoom = 1
    this.queue()
  }
  scaleBy(factor, x = this.width / 2, y = this.height / 2) {
    if (!this.scale) return
    const next = Math.max(1 / 64, Math.min(4096, this.zoom * factor)),
      ratio = 1 / this.scale - this.zoom / (next * this.scale)
    this.center[0] += (x - this.width / 2) * ratio
    this.center[1] -= (y - this.height / 2) * ratio
    this.zoom = next
    this.queue()
  }
  queue() {
    if (!this.frame && !this.disposed)
      this.frame = requestAnimationFrame(() => {
        this.frame = 0
        this.paint()
      })
  }
  paint() {
    if (!this.bounds) return
    const canvas = this.canvas,
      ctx = this.ctx,
      w = (this.width = canvas.clientWidth),
      h = (this.height = canvas.clientHeight)
    if (!w || !h) return
    const ratio = Math.min(devicePixelRatio || 1, 2),
      width = Math.round(w * ratio),
      height = Math.round(h * ratio)
    if (canvas.width !== width || canvas.height !== height) {
      canvas.width = width
      canvas.height = height
    }
    const [x, y, X, Y] = this.bounds,
      extent = Math.max(X - x, Y - y) || 1
    const scale = (this.scale =
      this.zoom *
      Math.min(
        Math.max(1, w - 56) / Math.max(X - x, extent * 0.001),
        Math.max(1, h - 56) / Math.max(Y - y, extent * 0.001)
      ))
    const [cx, cy] = this.center,
      left = cx - w / (2 * scale),
      right = cx + w / (2 * scale),
      top = cy + h / (2 * scale),
      bottom = cy - h / (2 * scale)
    ctx.setTransform(ratio, 0, 0, ratio, 0, 0)
    const choice = this.background.value
    const mode = choice === 'auto' ? document.documentElement.dataset.theme : choice
    this.renderer.setBackground(mode === 'dark' ? 'dark' : 'light')
    ctx.fillStyle = mode === 'dark' ? '#000000' : '#ffffff'
    ctx.fillRect(0, 0, w, h)
    ctx.translate(w / 2, h / 2)
    ctx.scale(scale, -scale)
    ctx.translate(-cx, -cy)
    this.renderer.paint(ctx, [left, bottom, right, top], scale, ratio, this.currentHit)
    this.percent.textContent = `${Number((100 * this.zoom).toFixed(this.zoom < 0.1 ? 1 : 0))}%`
  }
  findMatches(query) {
    return this.scene?.find(query) ?? []
  }
  showMatch(query, results, index, reveal) {
    const hit = results.at(index)
    if (!hit) return
    this.renderer.setMatches(results.matches)
    this.currentHit = {
      ...hit,
      highlight: { offsets: [hit.offset], length: query.length, current: hit.offset },
    }
    if (reveal) {
      const [x, y, X, Y] = hit.bounds
      this.center = [(x + X) / 2, (y + Y) / 2]
      const pixels = Math.hypot(hit.label.matrix[2], hit.label.matrix[3]) * this.scale
      if (pixels > 0 && pixels < 14) this.zoom = Math.min(4096, (this.zoom * 14) / pixels)
    }
    this.queue()
  }
  clearFind() {
    this.currentHit = null
    this.renderer?.setMatches(null)
    this.queue()
  }
  setVisible(visible) {
    if (this.visible === visible) return
    this.visible = visible
    clearTimeout(this.cacheTimer)
    if (visible) this.queue()
    else this.cacheTimer = setTimeout(() => {
      if (this.visible === false && !this.disposed) this.renderer?.clear()
    }, 2000)
  }
  applyPreferences(key) {
    if (key === 'theme' && this.background?.value === 'auto') this.queue()
    if (key === 'language' && this.canvas) this.canvas.setAttribute('aria-label', message('{0} 图纸预览', this.tab.name))
  }
  activate() {
    this.canvas?.focus({ preventScroll: true })
    this.queue()
  }
  flush() {}
  destroy() {
    this.disposed = true
    clearTimeout(this.cacheTimer)
    this.renderer?.clear()
    this.worker?.close()
    this.observer?.disconnect()
    cancelAnimationFrame(this.frame)
  }
}
