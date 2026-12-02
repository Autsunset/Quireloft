import { offsets } from './matches.js'

// Rust writes commands consecutively into a transferable Float64Array. Geometry stays in
// block-local coordinates. Only block references carry placement matrices.
const STROKE = 0,
  FILL = 1,
  CURVE = 2,
  TEXT = 3,
  INSERT = 4
const turn = Math.PI * 2
const font = '16px "Segoe UI", "Microsoft YaHei UI", sans-serif'
const identity = [1, 0, 0, 1, 0, 0]
const emptyBox = () => [Infinity, Infinity, -Infinity, -Infinity]
const valid = (b) => b[0] <= b[2] && b[1] <= b[3]
const intersects = (a, b) => a[0] <= b[2] && a[1] <= b[3] && a[2] >= b[0] && a[3] >= b[1]
function include(b, x, y) {
  if (Number.isFinite(x) && Number.isFinite(y)) {
    b[0] = Math.min(b[0], x)
    b[1] = Math.min(b[1], y)
    b[2] = Math.max(b[2], x)
    b[3] = Math.max(b[3], y)
  }
}
function unite(b, other) {
  if (valid(other)) {
    include(b, other[0], other[1])
    include(b, other[2], other[3])
  }
}
function combine(a, b) {
  return [
    a[0] * b[0] + a[2] * b[1],
    a[1] * b[0] + a[3] * b[1],
    a[0] * b[2] + a[2] * b[3],
    a[1] * b[2] + a[3] * b[3],
    a[0] * b[4] + a[2] * b[5] + a[4],
    a[1] * b[4] + a[3] * b[5] + a[5],
  ]
}
function transformBox(b, m) {
  if (!valid(b)) return emptyBox()
  const x = m[0] * b[0] + m[2] * b[1] + m[4],
    y = m[1] * b[0] + m[3] * b[1] + m[5]
  const w = b[2] - b[0],
    h = b[3] - b[1]
  return [
    x + Math.min(0, m[0] * w) + Math.min(0, m[2] * h),
    y + Math.min(0, m[1] * w) + Math.min(0, m[3] * h),
    x + Math.max(0, m[0] * w) + Math.max(0, m[2] * h),
    y + Math.max(0, m[1] * w) + Math.max(0, m[3] * h),
  ]
}
function inverse(m) {
  const [a, b, c, d, x, y] = m,
    det = a * d - b * c
  return det ? [d / det, -b / det, -c / det, a / det, (c * y - d * x) / det, (b * x - a * y) / det] : null
}
const density = (m) => Math.max(Math.hypot(m[0], m[1]), Math.hypot(m[2], m[3]))
function prepareText(ctx, value, matrix, align, vertical) {
  const lines = value.split(/\r\n?|\n/),
    height = 1 + (lines.length - 1) * 1.35
  const top = vertical === 1 ? 0 : vertical === 2 ? -height / 2 : vertical === 3 ? -height : -1
  let offset = 0
  const box = emptyBox(),
    rows = lines.map((text, i) => {
      const w = ctx.measureText(text).width / 16,
        x = (-w * align) / 2,
        y = top + 1 + i * 1.35
      include(box, x, -y - 0.25)
      include(box, x + w, 1 - y)
      const row = { text, x, y, offset }
      offset += text.length + 1
      return row
    })
  return { value, rows, matrix, area: transformBox(box, matrix) }
}

// Preserve the drawing colour when it has enough contrast. Otherwise move it
// towards black or white just far enough for thin lines and labels to stand out.
function previewInks(rgb) {
  if (rgb === 0 || rgb === 0xffffff) return { light: '#000000', dark: '#ffffff' }
  const channels = [rgb >> 16, (rgb >> 8) & 255, rgb & 255]
  function onBackground(dark) {
    for (let step = 0; step <= 16; step++) {
      const values = channels.map(v => Math.round(v + ((dark ? 255 : 0) - v) * step / 16))
      const [r, g, b] = values.map(v => v <= 10 ? v / 3294.6 : ((v / 255 + 0.055) / 1.055) ** 2.4)
      const luminance = 0.2126 * r + 0.7152 * g + 0.0722 * b
      if ((dark ? (luminance + 0.05) / 0.05 : 1.05 / (luminance + 0.05)) >= 4.5)
        return '#' + values.map(v => v.toString(16).padStart(2, '0')).join('')
    }
  }
  return { light: onBackground(false), dark: onBackground(true) }
}

function prepareShape(data, p, texts, ctx, inks) {
  const kind = data[p],
    shape = { kind, p, bounds: emptyBox() },
    b = shape.bounds
  const ink = data[p + 1]
  if (!inks.has(ink)) inks.set(ink, previewInks(ink))
  shape.ink = inks.get(ink)
  if (kind === STROKE || kind === FILL) {
    const count = data[p + 2]
    shape.end = p + 3 + count * 2
    for (let i = p + 3; i < shape.end; i += 2) include(b, data[i], data[i + 1])
  } else if (kind === CURVE) {
    shape.end = p + 10
    const x = data[p + 2],
      y = data[p + 3],
      ux = data[p + 4],
      uy = data[p + 5],
      vx = data[p + 6],
      vy = data[p + 7],
      start = data[p + 8],
      sweep = data[p + 9]
    const add = (t) =>
      include(b, x + ux * Math.cos(t) + vx * Math.sin(t), y + uy * Math.cos(t) + vy * Math.sin(t))
    add(start)
    add(start + sweep)
    for (const a of [Math.atan2(vx, ux), Math.atan2(vy, uy)]) {
      for (const t of [a, a + Math.PI]) if ((((t - start) % turn) + turn) % turn <= sweep) add(t)
    }
  } else {
    shape.end = p + 11
    const matrix = [data[p + 5], data[p + 6], data[p + 7], data[p + 8], data[p + 3], data[p + 4]]
    shape.text = prepareText(ctx, texts[data[p + 2]], matrix, data[p + 9], data[p + 10])
    shape.bounds = shape.text.area
  }
  return shape
}

export class CadScene {
  constructor({ blocks, texts, geometry }, ctx) {
    ctx.font = font
    this.data = geometry
    this.blocks = blocks.map(() => null)
    const inks = new Map()
    const build = (id) => {
      if (this.blocks[id]) return this.blocks[id]
      const block = { id, items: [], searchable: [], bounds: emptyBox(), weight: 0, uses: 0 }
      this.blocks[id] = block
      const [from, end] = blocks[id]
      for (let p = from; p < end;) {
        let item
        if (geometry[p] === INSERT) {
          const child = build(geometry[p + 1]),
            matrix = Array.from(geometry.subarray(p + 2, p + 8))
          item = { kind: INSERT, child, matrix, bounds: transformBox(child.bounds, matrix) }
          p += 8
          child.uses++
          block.weight = Math.min(1e9, block.weight + child.weight)
          if (child.searchable.length) block.searchable.push(item)
        } else {
          item = prepareShape(geometry, p, texts, ctx, inks)
          p = item.end
          block.weight += 1 + (item.kind === STROKE ? geometry[item.p + 2] / 16 : 0)
          if (item.text && valid(item.bounds)) block.searchable.push(item)
        }
        if (valid(item.bounds)) {
          block.items.push(item)
          unite(block.bounds, item.bounds)
        }
      }
      return block
    }
    this.root = build(0)
    this.bounds = this.root.bounds
  }
  find(query) {
    const indices = new Map(),
      matches = new Map()
    const index = (block) => {
      if (indices.has(block)) return indices.get(block)
      const result = { entries: [], length: 0 }
      for (const item of block.searchable) {
        let count
        if (item.child) count = index(item.child).length
        else {
          const found = offsets(item.text.value, query)
          count = found.length
          if (count) matches.set(item.text, { offsets: found, length: query.length })
        }
        if (count) {
          result.entries.push({ item, start: result.length })
          result.length += count
        }
      }
      indices.set(block, result)
      return result
    }
    const root = index(this.root)
    // Each placement contributes its own occurrences, but only the selected placement's
    // world coordinates need to be materialised. Repeated text is searched just once.
    function at(position) {
      if (position < 0 || position >= root.length) return
      let group = root,
        world = identity
      for (;;) {
        let lo = 0,
          hi = group.entries.length
        while (lo + 1 < hi) {
          const mid = Math.floor((lo + hi) / 2)
          if (group.entries[mid].start <= position) lo = mid
          else hi = mid
        }
        const { item, start } = group.entries[lo]
        position -= start
        if (item.child) {
          world = combine(world, item.matrix)
          group = indices.get(item.child)
          continue
        }
        const label = { ...item.text, matrix: combine(world, item.text.matrix) }
        return {
          label,
          bounds: transformBox(item.bounds, world),
          offset: matches.get(item.text).offsets[position],
        }
      }
    }
    return { length: root.length, at, matches }
  }
}

function text(ctx, label, hit, ink) {
  const [a, b, c, d, x, y] = label.matrix
  ctx.save()
  ctx.transform(a / 16, b / 16, -c / 16, -d / 16, x, y)
  for (const row of label.rows) {
    const x = row.x * 16,
      y = row.y * 16
    if (ink) {
      ctx.fillStyle = ink
      ctx.fillText(row.text, x, y)
    }
    if (hit)
      for (const pos of hit.offsets) {
        const from = Math.max(0, pos - row.offset),
          to = Math.min(row.text.length, pos + hit.length - row.offset)
        if (from >= to) continue
        const left = ctx.measureText(row.text.slice(0, from)).width,
          right = ctx.measureText(row.text.slice(0, to)).width
        ctx.fillStyle = pos === hit.current ? '#ffab51' : '#fff09a'
        ctx.fillRect(x + left, y - 16, right - left, 20)
        ctx.fillStyle = '#21170d'
        ctx.fillText(row.text.slice(from, to), x + left, y)
      }
  }
  ctx.restore()
}

function buildGrid(block) {
  const N = 16, [x0, y0, x1, y1] = block.bounds
  const w = x1 - x0, h = y1 - y0
  if (!(w > 0) || !(h > 0)) return null
  const cells = Array.from({ length: N * N }, () => [])
  const large = []
  const invW = N / w, invH = N / h
  for (let i = 0; i < block.items.length; i++) {
    const b = block.items[i].bounds
    const c0 = Math.max(0, Math.min(N - 1, Math.floor((b[0] - x0) * invW)))
    const c1 = Math.max(0, Math.min(N - 1, Math.floor((b[2] - x0) * invW)))
    const r0 = Math.max(0, Math.min(N - 1, Math.floor((b[1] - y0) * invH)))
    const r1 = Math.max(0, Math.min(N - 1, Math.floor((b[3] - y0) * invH)))
    if ((c1 - c0 + 1) * (r1 - r0 + 1) > 12) { large.push(i); continue }
    for (let r = r0; r <= r1; r++) for (let c = c0; c <= c1; c++) cells[r * N + c].push(i)
  }
  return { N, x0, y0, invW, invH, cells, large, stamp: new Uint32Array(block.items.length), tick: 0 }
}

function visibleItems(block, view) {
  if (block.items.length <= 1500) return block.items
  const b = block.bounds
  // Full-view render: skip grid overhead when viewport covers most of the block.
  if (view[0] <= b[0] && view[1] <= b[1] && view[2] >= b[2] && view[3] >= b[3]) return block.items
  if (block.grid === undefined) block.grid = buildGrid(block)
  const g = block.grid
  if (!g) return block.items
  const c0 = Math.max(0, Math.min(g.N - 1, Math.floor((view[0] - g.x0) * g.invW)))
  const c1 = Math.max(0, Math.min(g.N - 1, Math.floor((view[2] - g.x0) * g.invW)))
  const r0 = Math.max(0, Math.min(g.N - 1, Math.floor((view[1] - g.y0) * g.invH)))
  const r1 = Math.max(0, Math.min(g.N - 1, Math.floor((view[3] - g.y0) * g.invH)))
  const tick = ++g.tick
  if (tick === 0xffffffff) { g.stamp.fill(0); g.tick = 1 }
  const t = g.tick, out = []
  for (const idx of g.large) { g.stamp[idx] = t; out.push(block.items[idx]) }
  for (let r = r0; r <= r1; r++) {
    const row = r * g.N
    for (let c = c0; c <= c1; c++) {
      for (const idx of g.cells[row + c]) {
        if (g.stamp[idx] !== t) { g.stamp[idx] = t; out.push(block.items[idx]) }
      }
    }
  }
  return out
}

// A bounded cache of transparent block images at the current screen resolution.
// When zoomed far into a block, descend into the vector data and clip to the viewport.
// Each zoom level is regenerated from the drawing so labels and fine geometry remain readable.
export class CadRenderer {
  constructor(scene) {
    this.scene = scene
    this.background = 'dark'
    this.cache = new Map()
    this.pixels = 0
  }
  clear() {
    this.cache.clear()
    this.pixels = 0
  }
  setBackground(mode) {
    if (this.background !== mode) {
      this.background = mode
      this.clear()
    }
  }
  setMatches(matches) {
    if (this.matches !== matches) {
      this.matches = matches
      this.clear()
    }
  }
  image(block, scale, ratio) {
    if (block.uses < 2 || block.weight < 55 || !scale || !Number.isFinite(scale)) return
    const level = Math.round(Math.log2(scale) * 2) / 2,
      factor = 2 ** level,
      b = block.bounds,
      pad = 2
    const w = Math.max(1, Math.ceil((b[2] - b[0]) * factor)) + 2 * pad,
      h = Math.max(1, Math.ceil((b[3] - b[1]) * factor)) + 2 * pad
    if (w > 1536 || h > 1536 || w * h > 1_250_000) return
    const key = `${block.id}/${level}/${ratio}`,
      existing = this.cache.get(key)
    if (existing) {
      this.cache.delete(key)
      this.cache.set(key, existing)
      return existing
    }
    const canvas = document.createElement('canvas')
    canvas.width = w
    canvas.height = h
    const ctx = canvas.getContext('2d'),
      x = b[0] - pad / factor,
      y = b[1] - pad / factor
    ctx.setTransform(factor, 0, 0, factor, -x * factor, -y * factor)
    ctx.font = font
    ctx.lineJoin = ctx.lineCap = 'round'
    this.drawBlock(ctx, block, identity, b, factor, ratio)
    const value = { canvas, x, y, w: w / factor, h: h / factor }
    while (this.pixels + w * h > 4_000_000 && this.cache.size) {
      const oldest = this.cache.keys().next().value,
        old = this.cache.get(oldest)
      this.pixels -= old.canvas.width * old.canvas.height
      this.cache.delete(oldest)
    }
    this.pixels += w * h
    this.cache.set(key, value)
    return value
  }
  drawBlock(ctx, block, world, view, scale, ratio) {
    const localScale = scale * density(world)
    if (!localScale) return
    const d = this.scene.data
    let ink = null,
      segments = 0
    const flush = () => {
      if (segments) {
        ctx.stroke()
        segments = 0
      }
    }
    ctx.save()
    ctx.transform(...world)
    ctx.lineWidth = (1.2 * ratio) / localScale
    const cullSubpixel = block.items.length > 500
    for (const item of visibleItems(block, view)) {
      if (!intersects(item.bounds, view)) continue
      if (item.child) {
        flush()
        ink = null
        const next = combine(world, item.matrix),
          size = scale * density(next),
          image = this.image(item.child, size, ratio)
        if (image) {
          ctx.save()
          ctx.transform(...item.matrix)
          ctx.drawImage(image.canvas, image.x, image.y, image.w, image.h)
          ctx.restore()
        } else {
          const inv = inverse(item.matrix),
            clip = inv ? transformBox(view, inv) : item.child.bounds
          this.drawBlock(ctx, item.child, item.matrix, clip, localScale, ratio)
        }
        continue
      }
      const color = item.ink[this.background]
      if (item.text) {
        flush()
        ink = null
        text(ctx, item.text, this.matches?.get(item.text), color)
        continue
      }
      if (cullSubpixel && !(item.kind === STROKE && d[item.p + 2] === 1)) {
        const ib = item.bounds
        if ((ib[2] - ib[0]) * localScale < 0.35 && (ib[3] - ib[1]) * localScale < 0.35) continue
      }
      if (ink !== color || segments >= 512) {
        flush()
        ink = color
        ctx.strokeStyle = ink
      }
      if (!segments) ctx.beginPath()
      const p = item.p
      if (item.kind === CURVE) {
        const start = d[p + 8]
        ctx.save()
        ctx.transform(d[p + 4], d[p + 5], d[p + 6], d[p + 7], d[p + 2], d[p + 3])
        ctx.moveTo(Math.cos(start), Math.sin(start))
        ctx.arc(0, 0, 1, start, start + d[p + 9])
        ctx.restore()
        segments++
      } else {
        const fill = item.kind === FILL || d[p + 2] === 1
        if (fill) {
          flush()
          ctx.beginPath()
        }
        ctx.moveTo(d[p + 3], d[p + 4])
        for (let i = p + 5; i < item.end; i += 2) ctx.lineTo(d[i], d[i + 1])
        if (fill) {
          if (d[p + 2] === 1) ctx.arc(d[p + 3], d[p + 4], (1.8 * ratio) / localScale, 0, turn)
          ctx.closePath()
          ctx.fillStyle = color
          ctx.fill()
        } else segments++
      }
    }
    flush()
    ctx.restore()
  }
  paint(ctx, view, scale, ratio, current) {
    ctx.font = font
    ctx.lineJoin = ctx.lineCap = 'round'
    this.drawBlock(ctx, this.scene.root, identity, view, scale * ratio, ratio)
    if (current && intersects(current.bounds, view)) text(ctx, current.label, current.highlight)
  }
}
