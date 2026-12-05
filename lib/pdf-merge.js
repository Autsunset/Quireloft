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
import { message, ui } from './locale.js'

export async function openMerge(pane) {
  const dialog = element('dialog', 'pdf-merge')
  const title = element('h2', '', ui('文档合并'))
  dialog.setAttribute('aria-label', title.textContent)
  const picker = element('input')
  picker.type = 'file'
  picker.multiple = true
  picker.accept = '.pdf'
  picker.hidden = true
  const list = element('ol', 'merge-pages')
  const status = element('p', 'merge-status')
  status.setAttribute('role', 'status')
  const rows = [],
    files = [],
    paths = new Set()
  const sources = element('div', 'pdf-source-list'),
    selection = element('div', 'merge-selection'),
    all = element('input')
  all.type = 'checkbox'
  const allLabel = element('label', '', ui('全选'))
  allLabel.prepend(all)
  const removeFiles = button(ui('删除选中'), () => {
    const selected = new Set(files.filter((f) => f.checked))
    for (let i = files.length - 1; i >= 0; i--) if (selected.has(files[i])) files.splice(i, 1)
    for (let i = rows.length - 1; i >= 0; i--) if (selected.has(rows[i].file)) rows.splice(i, 1)
    drawSources()
  })
  all.onchange = () => {
    for (const f of files) f.checked = all.checked
    drawSources()
  }
  selection.append(allLabel, removeFiles)
  const worker = new DocumentWorker(
    new Worker(new URL('./pdf-worker.js', import.meta.url), { type: 'module' }),
    'PDF',
  )
  const filters = [{ name: 'PDF', extensions: ['pdf'] }]
  let nextPage = 0,
    busy = false
  const close = button(ui('取消'), () => dialog.close())
  const add = button(ui('添加 PDF'), async () => {
    if (!desktop) {
      picker.click()
      return
    }
    await run(async () => {
      for (const path of (await pickFiles(filters)) ?? []) {
        const source = await nativeSource(path)
        try {
          await append(source)
        } finally {
          await source.close()
        }
      }
    })
  })
  picker.onchange = async () => {
    const files = [...picker.files]
    picker.value = ''
    await run(async () => {
      for (const file of files) await append(browserSource(file))
    })
  }
  const save = button(ui('保存合并 PDF'), () =>
    run(async () => {
      const name = ui('合并文档.pdf')
      const path = desktop ? await pickDestination(name, filters) : null
      if (desktop && !path) return
      if (path && paths.has(pathKey(path))) throw Error(ui('请选择不同于源文件的保存位置。'))
      const bytes = await worker.call('mergeSave', [
        Uint32Array.from(
          rows.filter((row) => row.file.checked),
          (row) => row.id,
        ),
      ])
      await writeParts([bytes], null, name, path)
      dialog.close()
    }),
  )
  save.className = 'primary'
  const actions = element('div', 'dialog-actions'),
    next = button(ui('下一步'), () => step(true)),
    back = button(ui('上一步'), () => step(false))
  next.className = 'primary'
  actions.append(close, back, next, save)
  dialog.append(title, selection, sources, add, picker, list, status, actions)
  function step(ordering) {
    selection.hidden = sources.hidden = add.hidden = next.hidden = ordering
    list.hidden = back.hidden = save.hidden = !ordering
    if (ordering) draw()
    drawSources()
  }
  function drawSources() {
    sources.replaceChildren()
    for (const file of files) {
      const label = element('label', 'pdf-source-row'),
        check = element('input')
      check.type = 'checkbox'
      check.checked = file.checked
      check.onchange = () => {
        file.checked = check.checked
        drawSources()
      }
      label.append(check, element('span', '', file.name))
      sources.append(label)
    }
    const n = files.filter((f) => f.checked).length
    all.checked = !!n && n === files.length
    all.indeterminate = !!n && n < files.length
    removeFiles.disabled = busy || !n
    next.disabled = busy || !n
    save.disabled = busy || !rows.some((r) => r.file.checked)
  }
  step(false)
  dialog.addEventListener(
    'close',
    () => {
      worker.close()
      dialog.remove()
    },
    { once: true },
  )
  document.body.append(dialog)
  dialog.showModal()

  async function run(action) {
    if (busy) return
    busy = add.disabled = save.disabled = true
    sources.inert = selection.inert = true
    next.disabled = back.disabled = true
    list.inert = true
    status.textContent = ui('正在处理 PDF…')
    try {
      await action()
      status.textContent = ''
    } catch (error) {
      status.textContent = ui(error.message ?? String(error))
    } finally {
      busy = add.disabled = list.inert = sources.inert = selection.inert = back.disabled = false
      drawSources()
    }
  }
  async function append(source) {
    const bytes = await source.read(0, source.size)
    const count = await worker.call('mergeAdd', [bytes], [bytes.buffer]).catch((error) => {
      throw Error(`${source.name} · ${ui(error.message)}`)
    })
    if (source.path) paths.add(pathKey(source.path))
    const file = { name: source.name, checked: true }
    files.push(file)
    for (let i = 1; i <= count; i++)
      rows.push({ id: nextPage++, file, label: message('{0} · 第 {1} 页', source.name, i) })
    drawSources()
  }
  function move(row, index) {
    const from = rows.indexOf(row)
    if (from < 0 || index < 0 || index >= rows.length || from === index) return
    rows.splice(from, 1)
    rows.splice(index, 0, row)
    draw(row.id)
  }
  function draw(focusId) {
    const fragment = document.createDocumentFragment()
    const visible = rows.filter((r) => r.file.checked)
    visible.forEach((row, i) => {
      const li = element('li')
      li.tabIndex = -1
      const label = element('span', 'merge-page-name', row.label)
      label.title = row.label
      const control = (text, name, action) => {
        const b = button(text, action, ui(name))
        b.setAttribute('aria-label', ui(name))
        return b
      }
      const up = control('↑', '上移', () => move(row, rows.indexOf(visible[i - 1]))),
        down = control('↓', '下移', () => move(row, rows.indexOf(visible[i + 1])))
      up.disabled = i === 0
      down.disabled = i + 1 === visible.length
      const remove = control('×', '移除页面', () => {
        rows.splice(rows.indexOf(row), 1)
        draw()
        drawSources()
      })
      // Pointer capture also works in desktop WebViews that reserve native drag/drop for files.
      label.onpointerdown = (e) => {
        if (!e.isPrimary || e.button !== 0) return
        e.preventDefault()
        label.setPointerCapture(e.pointerId)
        li.classList.add('moving')
        label.onpointermove = (ev) => {
          const box = list.getBoundingClientRect()
          if (ev.clientY < box.top + 24) list.scrollTop -= 24
          else if (ev.clientY > box.bottom - 24) list.scrollTop += 24
        }
        label.onpointerup = (ev) => {
          const target = document.elementFromPoint(ev.clientX, ev.clientY)?.closest('li')
          if (target?.parentElement === list)
            move(row, rows.indexOf(visible[[...list.children].indexOf(target)]))
        }
        label.onlostpointercapture = () => {
          li.classList.remove('moving')
          label.onpointermove = label.onpointerup = null
        }
      }
      li.append(element('span', 'merge-position', String(i + 1)), label, up, down, remove)
      fragment.append(li)
    })
    list.replaceChildren(fragment)
    if (focusId !== undefined) list.children[visible.findIndex((row) => row.id === focusId)]?.focus()
  }
  await run(() => append(pane.tab.source))
}
