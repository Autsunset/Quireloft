const formats = [
  null,
  Uint8Array,
  Uint16Array,
  Int16Array,
  Float32Array,
  Float32Array,
  Int8Array,
  Uint32Array,
  Int32Array,
]
const names = ['RGBA', 'uint8', 'uint16', 'int16', 'float32', 'float16', 'int8', 'uint32', 'int32']
export function readPlane(packet) {
  const bytes = packet instanceof Uint8Array ? packet : new Uint8Array(packet)
  const header = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength)
  const w = header.getUint32(0, true),
    h = header.getUint32(4, true),
    kind = bytes[8],
    type = formats[kind]
  if (!w || !h || !names[kind] || bytes.byteLength !== 12 + w * h * (type?.BYTES_PER_ELEMENT ?? 4))
    throw Error('Invalid TIFF plane packet')
  const offset = bytes.byteOffset + 12
  return {
    w,
    h,
    format: names[kind],
    invert: !!bytes[9],
    swapped: !!bytes[10],
    orientation: bytes[11] || 1,
    samples: type ? new type(bytes.buffer, offset, w * h) : null,
    rgba: type ? null : new Uint8ClampedArray(bytes.buffer, offset, w * h * 4),
  }
}
export function measure(plane, box = { x: 0, y: 0, w: plane.w, h: plane.h }) {
  let min = Infinity,
    max = -Infinity,
    sum = 0,
    correction = 0,
    count = 0
  for (let row = box.y; row < box.y + box.h; row++) {
    const end = row * plane.w + box.x + box.w
    for (let i = end - box.w; i < end; i++) {
      const v = plane.samples[i]
      if (!Number.isFinite(v)) continue
      min = Math.min(v, min)
      max = Math.max(v, max)
      count++
      const next = sum + v
      correction += Math.abs(sum) >= Math.abs(v) ? sum - next + v : v - next + sum
      sum = next
    }
  }
  return {
    count,
    min: count ? min : null,
    max: count ? max : null,
    mean: count ? (sum + correction) / count : null,
  }
}
export function autoRange(plane) {
  let min = Infinity,
    max = -Infinity
  for (const value of plane.samples)
    if (Number.isFinite(value)) {
      min = Math.min(min, value)
      max = Math.max(max, value)
    }
  return min === Infinity ? [0, 1] : min === max ? [min, min + Math.max(1, Math.abs(min) * 1e-7)] : [min, max]
}
export function paintPlane(plane, range, color, into, region, background) {
  const { x = 0, y = 0, w = plane.w, h = plane.h, dw = w, dh = h } = region ?? {}
  if (!plane.samples && !region) return plane.rgba
  const out = into ?? new Uint8ClampedArray(dw * dh * 4)
  const [low, high] = range ?? [0, 255],
    factor = 255 / (high - low)
  for (let dy = 0; dy < dh; dy++) {
    const row = (y + Math.floor((dy * h) / dh)) * plane.w + x
    for (let dx = 0; dx < dw; dx++) {
      const source = row + Math.floor((dx * w) / dw),
        pos = (dy * dw + dx) * 4
      if (!plane.samples) {
        for (let k = 0; k < 4; k++) out[pos + k] = plane.rgba[4 * source + k]
        continue
      }
      const value = plane.samples[source]
      let level = 0
      if (Number.isFinite(value)) {
        level = Math.min(255, Math.max(0, Math.round((value - low) * factor)))
        if (plane.invert) level = 255 - level
      }
      if (color)
        for (let k = 0; k < 3; k++)
          out[pos + k] =
            (background ? background[4 * source + k] : out[pos + k]) + Math.round((level * color[k]) / 255)
      else out[pos] = out[pos + 1] = out[pos + 2] = level
      out[pos + 3] = 255
    }
  }
  return out
}
const metres = {
  m: 1,
  cm: 1e-2,
  mm: 1e-3,
  µm: 1e-6,
  μm: 1e-6,
  um: 1e-6,
  nm: 1e-9,
  Å: 1e-10,
  pm: 1e-12,
  in: 0.0254,
  inch: 0.0254,
}
export function area(calibration, box, swapped) {
  const { x, y } = calibration,
    count = box.w * box.h
  if (!x || !y) return [count, 'px²']
  const [a, b] = swapped ? [y, x] : [x, y]
  if (a.unit === b.unit) return [count * a.value * b.value, `${a.unit}²`]
  if (metres[a.unit] && metres[b.unit])
    return [(count * a.value * b.value * metres[b.unit]) / metres[a.unit], `${a.unit}²`]
  return [count * a.value * b.value, `${a.unit}·${b.unit}`]
}
// ImageJ rectangle ROI, exclusive right and bottom edges, with a C/Z/T header.
export function imagejRoi(box, { c, z, t }, hyperstack) {
  const bytes = new Uint8Array(128),
    view = new DataView(bytes.buffer)
  bytes.set([73, 111, 117, 116])
  view.setUint16(4, 228)
  bytes[6] = 1
  for (const [i, n] of [box.y, box.x, box.y + box.h, box.x + box.w].entries()) view.setUint16(8 + 2 * i, n)
  view.setUint32(60, 64)
  if (hyperstack) {
    view.setUint32(68, c + 1)
    view.setUint32(72, z + 1)
    view.setUint32(76, t + 1)
  } else view.setUint32(56, z + 1)
  return bytes
}

export function sourcePoint(f, x, y) {
  switch (f.orientation) {
    case 2:
      return [f.w - 1 - x, y]
    case 3:
      return [f.w - 1 - x, f.h - 1 - y]
    case 4:
      return [x, f.h - 1 - y]
    case 5:
      return [y, x]
    case 6:
      return [y, f.w - 1 - x]
    case 7:
      return [f.h - 1 - y, f.w - 1 - x]
    case 8:
      return [f.h - 1 - y, x]
    default:
      return [x, y]
  }
}
export function sourceBox(f, b) {
  const [x, y] = sourcePoint(f, b.x, b.y),
    [x2, y2] = sourcePoint(f, b.x + b.w - 1, b.y + b.h - 1)
  return { x: Math.min(x, x2), y: Math.min(y, y2), w: Math.abs(x - x2) + 1, h: Math.abs(y - y2) + 1 }
}
