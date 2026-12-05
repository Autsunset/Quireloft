import { button, element } from './dom.js'
import { ui } from './locale.js'
import { field, options, pageGroups, pageCanvas, previewPager, toolDialog } from './pdf-tools.js'

import { printSides, appendPrintCell, updateSideWatermarks } from './pdf-imposition.js'

function numberInput(min, max, value) {
  const input = element('input')
  input.type = 'number'
  input.min = min
  input.max = max
  input.value = value
  return input
}
function checkbox(checked) {
  const input = element('input')
  input.type = 'checkbox'
  input.checked = checked
  return input
}
export async function printSettings(pane) {
  if (pane.restoring) await pane.reopening
  const { dialog, content, actions, status } = toolDialog('打印')
  const controls = element('section', 'pdf-tool-controls'),
    preview = element('div', 'pdf-preview'),
    paperView = element('div', 'pdf-preview-paper')
  const range = options([
      ['all', '所有页面'],
      ['current', '当前页面'],
      ['custom', '指定页码'],
    ]),
    input = element('input')
  input.placeholder = '1-3, 5'
  const paper = options([
      ['a4', 'A4'],
      ['letter', 'Letter'],
      ['original', '原页面大小'],
    ]),
    direction = options([
      ['auto', '自动方向'],
      ['portrait', '纵向'],
      ['landscape', '横向'],
    ])
  const scale = options([
      ['fit', '适合纸张'],
      ['actual', '实际大小'],
      ['shrink', '仅缩小过大页面'],
      ['custom', '自定义比例'],
    ]),
    margin = element('input')
  margin.type = 'number'
  margin.min = 0
  margin.max = 40
  margin.value = 4
  const color = options([
      ['color', '彩色'],
      ['gray', '灰度'],
    ]),
    parity = options([
      ['all', '全部'],
      ['odd', '奇数页'],
      ['even', '偶数页'],
    ]),
    reverse = element('input')
  reverse.type = 'checkbox'
  const custom = field('页码', input)
  const modes = element('div', 'pdf-print-modes')
  modes.setAttribute('role', 'group')
  modes.setAttribute('aria-label', ui('打印方式'))
  let mode = 'single'
  for (const [id, title] of [
    ['single', '页面大小'],
    ['multiple', '一张多页'],
    ['booklet', '小册子'],
  ]) {
    const tab = button(ui(title), () => {
      mode = id
      sync()
    })
    tab.dataset.mode = id
    modes.append(tab)
  }
  const percent = numberInput(1, 1000, 100),
    percentRow = field('比例 (%)', percent)
  const perSheet = options([
    ['2x1', '2'],
    ['2x2', '4'],
    ['3x2', '6'],
    ['3x3', '9'],
    ['4x4', '16'],
    ['custom', '自定义'],
  ])
  perSheet.value = '2x2'
  const cols = numberInput(1, 8, 2),
    rows = numberInput(1, 8, 2),
    colsRow = field('列数', cols),
    rowsRow = field('行数', rows)
  const order = options([
    ['rows', '先横后纵，从左到右'],
    ['rows-rtl', '先横后纵，从右到左'],
    ['columns', '先纵后横，从左到右'],
    ['columns-rtl', '先纵后横，从右到左'],
  ])
  const border = checkbox(false),
    center = checkbox(true),
    rotate = checkbox(true)
  const subset = options([
      ['both', '正面和背面'],
      ['fronts', '仅正面'],
      ['backs', '仅背面'],
    ]),
    binding = options([
      ['left', '左侧装订'],
      ['right', '右侧装订'],
    ])
  const single = element('div', 'pdf-mode-settings'),
    multiple = element('div', 'pdf-mode-settings'),
    booklet = element('div', 'pdf-mode-settings'),
    hint = element('small', 'pdf-booklet-hint')
  const watermark = checkbox(false),
    watermarkText = element('input'),
    watermarkColor = element('input')
  watermarkText.value = ui('内部资料')
  watermarkColor.type = 'color'
  watermarkColor.value = '#646b74'
  const opacity = numberInput(1, 100, 28)
  opacity.type = 'range'
  const opacityRow = field('不透明度', opacity),
    opacityValue = element('span', 'pdf-opacity-value')
  opacity.setAttribute('aria-label', ui('不透明度'))
  opacityRow.classList.add('pdf-opacity')
  opacityRow.append(opacityValue)
  const tilt = options([
    ['-30', '斜向'],
    ['0', '水平'],
  ])
  const markSettings = element('div', 'pdf-mode-settings')
  markSettings.append(
    field('水印文字', watermarkText),
    field('水印颜色', watermarkColor),
    opacityRow,
    field('水印方向', tilt),
  )
  const measure = element('canvas').getContext('2d')
  measure.font = '600 100px sans-serif'
  single.append(field('缩放', scale), percentRow)
  multiple.append(
    field('每张页数', perSheet),
    colsRow,
    rowsRow,
    field('页面顺序', order),
    field('打印边框', border),
  )
  booklet.append(field('小册子子集', subset), field('装订', binding), hint)
  controls.append(
    modes,
    single,
    multiple,
    booklet,
    field('自定义水印', watermark),
    markSettings,
    field('打印范围', range),
    custom,
    field('奇偶页', parity),
    field('逆序打印', reverse),
    field('纸张大小', paper),
    field('纸张方向', direction),
    field('页边距 (mm)', margin),
    field('自动居中', center),
    field('自动旋转', rotate),
    field('颜色', color),
  )
  let cfg,
    gen = 0
  const pager = previewPager(draw),
    print = button(ui('打印'), () => dialog.close('print'))
  print.className = 'primary'
  preview.append(paperView, pager.nav)
  content.append(controls, preview)
  actions.append(print)
  async function draw(index) {
    const token = ++gen
    try {
      const side = cfg.sides[index],
        fragment = document.createDocumentFragment()
      paperView.style.aspectRatio = `${side.pw}/${side.ph}`
      paperView.style.width = `min(100%, ${(side.pw / side.ph) * 42}vh)`
      paperView.replaceChildren()
      for (const cell of side.cells) {
        const size = pane.sizes[cell.page]
        const canvas = await pageCanvas(
          pane.worker,
          cell.page,
          Math.min(1, Math.max(64, (480 * cell.width) / side.pw) / size[0]),
          cfg.color,
        )
        if (token !== gen || !dialog.open) return
        appendPrintCell(fragment, side, cell, canvas)
      }
      updateSideWatermarks(fragment, side, cfg.watermark)
      paperView.replaceChildren(fragment)
    } catch (e) {
      if (token === gen && dialog.open) status.textContent = e.message
    }
  }
  function syncWatermark() {
    markSettings.hidden = !watermark.checked
    opacityValue.textContent = `${opacity.value}%`
    opacity.setAttribute('aria-valuetext', opacityValue.textContent)
    if (!cfg) return
    const text = watermarkText.value.trim()
    let ink = watermarkColor.value
    if (cfg.color === 'gray') {
      const [r, g, b] = ink
        .slice(1)
        .match(/../g)
        .map((hex) => parseInt(hex, 16))
      const gray = Math.round((299 * r + 587 * g + 114 * b) / 1000)
      ink = `rgb(${gray},${gray},${gray})`
    }
    cfg.watermark =
      watermark.checked && text
        ? {
            text,
            color: ink,
            opacity: opacity.valueAsNumber / 100,
            angle: Number(tilt.value),
            widthEm: measure.measureText(text).width / 100,
          }
        : null
    print.disabled = watermark.checked && !text
    status.textContent = print.disabled ? ui('请输入水印文字。') : ''
    if (paperView.childElementCount) updateSideWatermarks(paperView, cfg.sides[pager.index], cfg.watermark)
  }
  function sync() {
    custom.hidden = range.value !== 'custom'
    for (const tab of modes.children) tab.setAttribute('aria-pressed', String(tab.dataset.mode === mode))
    single.hidden = mode !== 'single'
    multiple.hidden = mode !== 'multiple'
    booklet.hidden = mode !== 'booklet'
    percentRow.hidden = scale.value !== 'custom'
    colsRow.hidden = rowsRow.hidden = perSheet.value !== 'custom'
    ++gen
    try {
      let pages =
        range.value === 'all'
          ? Array.from({ length: pane.count }, (_, i) => i)
          : range.value === 'current'
            ? [pane.page]
            : [...new Set(pageGroups(input.value, pane.count).flat())]
      if (parity.value !== 'all') pages = pages.filter((i) => i % 2 === (parity.value === 'odd' ? 0 : 1))
      if (reverse.checked) pages.reverse()
      if (!pages.length) throw Error(ui('请选择至少一页。'))
      if (!margin.value || !margin.validity.valid) throw Error(ui('页边距应为 0–40 mm。'))
      let grid = [1, 1]
      if (mode === 'multiple') {
        grid =
          perSheet.value === 'custom'
            ? [cols.valueAsNumber, rows.valueAsNumber]
            : perSheet.value.split('x').map(Number)
        if (grid.some((n) => !Number.isInteger(n) || n < 1 || n > 8)) throw Error(ui('行数和列数应为 1–8。'))
      } else if (mode === 'booklet') grid = [2, 1]
      if (mode === 'single' && scale.value === 'custom' && (!percent.value || !percent.validity.valid))
        throw Error(ui('比例应为 1–1000%。'))
      cfg = {
        mode,
        cols: grid[0],
        rows: grid[1],
        order: order.value,
        border: border.checked,
        subset: subset.value,
        binding: binding.value,
        center: center.checked,
        rotate: rotate.checked,
        percent: percent.valueAsNumber,
        pages,
        paper: paper.value,
        direction: direction.value,
        scale: scale.value,
        margin: margin.valueAsNumber,
        color: color.value,
      }
      status.textContent = ''
      print.disabled = false
      cfg.sides = printSides(pane.sizes, cfg)
      if (mode === 'booklet')
        hint.textContent =
          subset.value !== 'both'
            ? ui('手动双面打印时，分两次输出正面和背面。')
            : ui(
                cfg.sides[0].pw > cfg.sides[0].ph
                  ? '在系统打印窗口选择双面、短边翻转。'
                  : '在系统打印窗口选择双面、长边翻转。',
              )
      const index = pager.reset(cfg.sides.length)
      paperView.replaceChildren()
      syncWatermark()
      void draw(index)
    } catch (e) {
      cfg = null
      print.disabled = true
      status.textContent = e.message
      paperView.replaceChildren()
      pager.reset(0)
    }
  }
  controls.oninput = (event) => {
    if (event.target === watermark || markSettings.contains(event.target)) syncWatermark()
    else sync()
  }
  sync()
  return new Promise((resolve) =>
    dialog.addEventListener('close', () => resolve(dialog.returnValue === 'print' ? cfg : null), {
      once: true,
    }),
  )
}
