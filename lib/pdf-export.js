import { open } from '@tauri-apps/plugin-dialog'
import { join } from '@tauri-apps/api/path'
import { button, element } from './dom.js'
import { DocumentWorker } from './document-worker.js'
import {
  browserSource,
  desktop,
  nativeSource,
  pathKey,
  pickDestination,
  pickFiles,
  writeParts,
} from './files.js'
import { ui, message } from './locale.js'
import { canvasBlob, field, options, pageCanvas, pageGroups, previewPager, toolDialog } from './pdf-tools.js'

function groupPages(count, mode, range, interval) {
  if (mode === 'ranges') return pageGroups(range, count)
  const n = mode === 'each' ? 1 : Number(interval)
  if (!Number.isSafeInteger(n) || n < 1) throw Error(ui('每组页数必须为正整数。'))
  return Array.from({ length: Math.ceil(count / n) }, (_, g) =>
    Array.from({ length: Math.min(n, count - g * n) }, (_, j) => g * n + j),
  )
}
function stem(name) {
  return name.replace(/\.pdf$/i, '').replace(/[<>:"/\\|?*\x00-\x1f]/g, '_') || 'PDF'
}
async function imageBytes(canvas, type) {
  const blob = await canvasBlob(canvas, type)
  canvas.width = canvas.height = 0
  return new Uint8Array(await blob.arrayBuffer())
}
async function buildImage(worker, sizes, pages, scale, color, type, long) {
  if (!long || pages.length === 1) return imageBytes(await pageCanvas(worker, pages[0], scale, color), type)
  // Calculate output dimensions before reserving a contiguous canvas for the stack.
  const dimensions = pages.map((i) => {
    const [w, h] = sizes[i],
      s = Math.min(scale, 8192 / Math.max(w, h), Math.sqrt(4_000_000 / (w * h)))
    return [Math.max(1, Math.ceil(w * s)), Math.max(1, Math.ceil(h * s))]
  })
  const width = Math.max(...dimensions.map((d) => d[0])),
    height = dimensions.reduce((sum, d) => sum + d[1], 0)
  if (height > 32767 || width * height > 32_000_000)
    throw Error(ui('长图尺寸过大，请减少页数、降低清晰度或选择逐页输出。'))
  const result = element('canvas')
  result.width = width
  result.height = height
  const ctx = result.getContext('2d')
  ctx.fillStyle = 'white'
  ctx.fillRect(0, 0, width, height)
  let y = 0
  for (const [index, i] of pages.entries()) {
    const canvas = await pageCanvas(worker, i, scale, color),
      [w, h] = dimensions[index]
    ctx.drawImage(canvas, Math.floor((width - w) / 2), y, w, h)
    y += h
    canvas.width = canvas.height = 0
  }
  return imageBytes(result, type)
}

export function openPdfExport(pane, mode) {
  const split = mode === 'split',
    title = split ? '文档拆分' : '输出为图片'
  const { dialog, content, status, actions, cancel } = toolDialog(title),
    controls = element('section', 'pdf-tool-controls')
  const files = [{ name: pane.tab.name, source: pane.tab.source, count: pane.count, checked: true }],
    paths = new Set()
  if (pane.tab.source.path) paths.add(pathKey(pane.tab.source.path))
  const list = element('div', 'pdf-source-list'),
    picker = element('input')
  picker.type = 'file'
  picker.accept = '.pdf'
  picker.multiple = !split
  picker.hidden = true
  const method = options(
    split
      ? [
          ['each', '逐页拆分'],
          ['interval', '按固定页数拆分'],
          ['ranges', '按页码范围拆分'],
        ]
      : [
          ['each', '逐页输出'],
          ['long', '合成长图'],
        ],
  )
  const interval = element('input')
  interval.type = 'number'
  interval.min = 1
  interval.value = 2
  const range = element('input')
  range.placeholder = split ? '1-3, 4-6' : '1-3, 5'
  const useRange = options([
      ['all', '所有页面'],
      ['custom', '指定页码'],
    ]),
    format = options([
      ['png', 'PNG'],
      ['jpg', 'JPEG'],
    ])
  const quality = options([
    ['1', '1 倍'],
    ['2', '2 倍'],
    ['3', '3 倍'],
  ])
  quality.value = '2'
  const color = options([
    ['color', '彩色'],
    ['gray', '灰度'],
    ['mono', '黑白'],
  ])
  const intervalRow = field('每组页数', interval),
    rangeRow = field('页码', range)
  const preview = element('div', 'pdf-preview'),
    picture = element('div', 'pdf-image-preview'),
    pager = previewPager(showPage)
  const start = button(ui(split ? '开始拆分' : '开始输出'), exportAll)
  start.className = 'primary'
  const add = button(ui(split ? '选择 PDF' : '添加 PDF'), async () => {
    if (!desktop) {
      picker.click()
      return
    }
    try {
      const chosen = await pickFiles([{ name: 'PDF', extensions: ['pdf'] }], !split)
      if (chosen) await addFiles(chosen.map((path) => ({ path, name: path.split(/[\\/]/).pop() })))
    } catch (e) {
      status.textContent = e.message
    }
  })
  picker.onchange = () => {
    const docs = [...picker.files].map((file) => ({ name: file.name, source: browserSource(file) }))
    picker.value = ''
    void addFiles(docs)
  }
  let current = files[0],
    viewWorker = pane.worker,
    owned = null,
    previewToken = 0,
    busy = false,
    loading = false
  cancel.onclick = () => dialog.close()
  dialog.addEventListener('close', () => {
    ++previewToken
    owned?.close()
  })
  async function sourceFor(doc, action) {
    const source = doc.source ?? (await nativeSource(doc.path))
    try {
      return await action(source)
    } finally {
      if (!doc.source) await source.close()
    }
  }
  async function openDoc(doc, worker) {
    const n = await sourceFor(doc, (source) => worker.open(source))
    if (!n) throw Error(ui('请先提供未加密的 PDF 副本。'))
    doc.count = n
  }
  async function addFiles(docs) {
    if (!docs.length || busy || loading) return
    if (split) files.length = 0
    for (const doc of docs) {
      doc.checked = true
      files.push(doc)
      if (doc.path) paths.add(pathKey(doc.path))
    }
    await select(docs[0])
  }
  function drawFiles() {
    list.replaceChildren()
    for (const doc of files) {
      const row = element('div', 'pdf-source-row')
      if (!split) {
        const check = element('input')
        check.type = 'checkbox'
        check.checked = doc.checked
        check.setAttribute('aria-label', doc.name)
        check.onchange = () => {
          doc.checked = check.checked
          sync(false)
        }
        row.append(check)
      }
      const b = button(doc.name, () => select(doc))
      b.setAttribute('aria-pressed', String(doc === current))
      row.append(b)
      list.append(row)
    }
  }
  async function select(doc) {
    if (busy || loading) return
    loading = true
    add.disabled = start.disabled = true
    current = doc
    drawFiles()
    owned?.close()
    owned = null
    viewWorker = null
    try {
      if (doc.source === pane.tab.source) {
        if (pane.restoring) await pane.reopening
        viewWorker = pane.worker
      } else {
        owned = pane.newWorker()
        await openDoc(doc, owned)
        viewWorker = owned
      }
      status.textContent = ''
      pager.reset(doc.count)
      sync()
    } catch (e) {
      owned?.close()
      owned = null
      picture.replaceChildren()
      pager.reset(0)
      status.textContent = `${doc.name} · ${ui(e.message)}`
    } finally {
      loading = false
      add.disabled = false
      sync(false)
    }
  }
  async function showPage(i) {
    const token = ++previewToken
    if (!viewWorker) return
    try {
      const sizes = await viewWorker.call('sizes'),
        canvas = await pageCanvas(
          viewWorker,
          i,
          Math.min(1, 520 / Math.max(...sizes[i])),
          split ? 'color' : color.value,
        )
      if (dialog.open && token === previewToken) picture.replaceChildren(canvas)
    } catch (e) {
      if (dialog.open && token === previewToken) status.textContent = ui(e.message)
    }
  }
  function sync(redraw = true) {
    intervalRow.hidden = method.value !== 'interval'
    rangeRow.hidden = split ? method.value !== 'ranges' : useRange.value !== 'custom'
    start.disabled = busy || loading || !files.some((d) => d.checked)
    if (redraw && viewWorker) void showPage(pager.index)
  }
  if (!split) {
    const selectAll = element('input')
    selectAll.type = 'checkbox'
    selectAll.checked = true
    selectAll.onchange = () => {
      for (const doc of files) doc.checked = selectAll.checked
      drawFiles()
      sync(false)
    }
    list.addEventListener('change', () => {
      selectAll.checked = files.every((d) => d.checked)
      selectAll.indeterminate = !selectAll.checked && files.some((d) => d.checked)
    })
    controls.append(field('全选', selectAll))
  }
  controls.append(list, add, picker, field(split ? '拆分方式' : '输出方式', method))
  if (split) controls.append(intervalRow)
  else controls.append(field('输出范围', useRange))
  controls.append(rangeRow)
  if (!split) controls.append(field('输出格式', format), field('清晰度', quality), field('颜色', color))
  preview.append(picture, pager.nav)
  content.append(controls, preview)
  actions.append(start)
  controls.oninput = () => sync(false)
  color.onchange = () => sync()
  drawFiles()
  pager.reset(pane.count, pane.page)
  sync()

  async function exportAll() {
    if (busy || loading) return
    busy = true
    start.disabled = true
    controls.inert = true
    let written = 0
    const selected = files.filter((d) => d.checked),
      zipEntries = Object.create(null),
      names = new Set()
    let folder = null
    try {
      for (const doc of selected) {
        let worker = viewWorker,
          release = false
        try {
          if (split || doc !== current || !worker) {
            worker = pane.newWorker()
            release = true
            if (split) {
              const bytes = await sourceFor(doc, (s) => s.read(0, s.size))
              doc.count = await worker.call('mergeAdd', [bytes], [bytes.buffer])
            } else if (doc.source === pane.tab.source) {
              worker.close()
              release = false
              worker = pane.worker
            } else await openDoc(doc, worker)
          }
          const pages = split
            ? []
            : useRange.value === 'all'
              ? Array.from({ length: doc.count }, (_, i) => i)
              : [...new Set(pageGroups(range.value, doc.count).flat())]
          const groups = split
            ? groupPages(doc.count, method.value, range.value, interval.value)
            : method.value === 'long'
              ? [pages]
              : pages.map((i) => [i])
          const multiple = selected.length > 1 || groups.length > 1,
            sizes = split ? null : await worker.call('sizes')
          if (desktop && multiple && !folder) {
            folder = await open({ directory: true, title: ui('选择输出文件夹') })
            if (!folder) return
          }
          for (const group of groups) {
            if (!dialog.open) return
            const first = group[0] + 1,
              last = group.at(-1) + 1,
              ext = split ? 'pdf' : format.value
            const prefix = `${stem(doc.name)}_${first}${group.length > 1 ? `-${last}` : ''}`
            let name = `${prefix}.${ext}`,
              ordinal = 1
            while (names.has(name.toLowerCase())) name = `${prefix} (${++ordinal}).${ext}`
            names.add(name.toLowerCase())
            status.textContent = name
            const path = desktop
              ? multiple
                ? await join(folder, name)
                : await pickDestination(name, [{ name: ext.toUpperCase(), extensions: [ext] }])
              : null
            if (desktop && !path) return
            if (path && paths.has(pathKey(path))) throw Error(ui('请选择不同于源文件的保存位置。'))
            const bytes = split
              ? await worker.call('mergeSave', [Uint32Array.from(group)])
              : await buildImage(
                  worker,
                  sizes,
                  group,
                  Number(quality.value),
                  color.value,
                  ext === 'jpg' ? 'image/jpeg' : 'image/png',
                  method.value === 'long',
                )
            if (!dialog.open) return
            if (!desktop && multiple) zipEntries[name] = bytes
            else {
              await writeParts([bytes], null, name, path, undefined, multiple)
              written++
            }
          }
        } finally {
          if (release) worker.close()
        }
      }
      if (Object.keys(zipEntries).length) {
        const { zipSync } = await import('fflate')
        await writeParts(
          [zipSync(zipEntries, { level: 0 })],
          null,
          `${stem(selected[0].name)}_${ui(title)}.zip`,
        )
      }
      dialog.close()
    } catch (e) {
      status.textContent =
        (written ? message('已输出 {0} 个文件。', written) + ' ' : '') + ui(e.message ?? String(e))
    } finally {
      busy = false
      controls.inert = false
      sync(false)
    }
  }
}
