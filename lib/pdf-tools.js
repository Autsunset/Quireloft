import { element, button } from './dom.js'
import { ui } from './locale.js'

export function pageGroups(text, count) {
  const groups = []
  for (const token of text.trim().split(/[,，]/)) {
    const match = /^(\d+)(?:\s*[-–]\s*(\d+))?$/.exec(token.trim())
    const first = Number(match?.[1]),
      last = Number(match?.[2] ?? first)
    if (!match || first < 1 || last < first || last > count) throw Error(ui('页码超出范围或格式有误。'))
    groups.push(Array.from({ length: last - first + 1 }, (_, i) => first - 1 + i))
  }
  return groups
}

export function options(items) {
  const select = element('select')
  for (const [value, label] of items) select.add(new Option(ui(label), value))
  return select
}
export function field(label, control) {
  const row = element('label', 'pdf-setting', ui(label))
  row.append(control)
  return row
}
export function toolDialog(name) {
  const dialog = element('dialog', 'pdf-tool-dialog')
  dialog.setAttribute('aria-label', ui(name))
  const heading = element('h2', '', ui(name)),
    content = element('div', 'pdf-tool-content')
  const status = element('p', 'pdf-tool-status')
  status.setAttribute('role', 'status')
  const actions = element('div', 'dialog-actions')
  const cancel = button(ui('取消'), () => dialog.close())
  actions.append(cancel)
  dialog.append(heading, content, status, actions)
  document.body.append(dialog)
  dialog.showModal()
  dialog.addEventListener('close', () => dialog.remove(), { once: true })
  return { dialog, content, status, actions, cancel }
}

export async function pageCanvas(worker, page, scale, color = 'color') {
  const bitmap = await worker.call('render', [{ page, scale, pixelRatio: 1 }])
  const pixels = new Uint8ClampedArray(
    bitmap.pixels.buffer,
    bitmap.pixels.byteOffset,
    bitmap.pixels.byteLength,
  )
  if (color !== 'color')
    for (let i = 0; i < pixels.length; i += 4) {
      const gray = Math.round((299 * pixels[i] + 587 * pixels[i + 1] + 114 * pixels[i + 2]) / 1000)
      pixels[i] = pixels[i + 1] = pixels[i + 2] = color === 'mono' ? (gray < 128 ? 0 : 255) : gray
    }
  const canvas = element('canvas')
  canvas.width = bitmap.width
  canvas.height = bitmap.height
  canvas.getContext('2d').putImageData(new ImageData(pixels, bitmap.width, bitmap.height), 0, 0)
  return canvas
}
export function canvasBlob(canvas, type = 'image/png') {
  return new Promise((resolve, reject) =>
    canvas.toBlob((blob) => (blob ? resolve(blob) : reject(Error(ui('无法生成图像。')))), type, 0.94),
  )
}

export function previewPager(update) {
  let index = 0,
    total = 0
  const nav = element('div', 'pdf-preview-nav'),
    count = element('span')
  const prev = button(
    '‹',
    () => {
      index--
      sync()
      update(index)
    },
    ui('上一页'),
  )
  const next = button(
    '›',
    () => {
      index++
      sync()
      update(index)
    },
    ui('下一页'),
  )
  nav.append(prev, count, next)
  function sync() {
    prev.disabled = index <= 0
    next.disabled = index >= total - 1
    count.textContent = total ? `${index + 1} / ${total}` : '—'
  }
  return {
    nav,
    reset(n, start = 0) {
      total = n
      index = Math.max(0, Math.min(start, n - 1))
      sync()
      return index
    },
    get index() {
      return index
    },
  }
}
