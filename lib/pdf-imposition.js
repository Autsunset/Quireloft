// Page indices remain zero-based until displayed. Each side is stored in physical
// row-major order, independent of the order in which the document is read.
function arrangePages(pages, cfg) {
  if (cfg.mode === 'booklet') {
    const length = Math.ceil(pages.length / 4) * 4
    const sides = []
    for (let left = 0; left < length / 2; left += 2) {
      const right = length - 1 - left
      const add = (a, b) => sides.push(cfg.binding === 'right' ? [pages[b], pages[a]] : [pages[a], pages[b]])
      if (cfg.subset !== 'backs') add(right, left)
      if (cfg.subset !== 'fronts') add(left + 1, right - 1)
    }
    return sides
  }
  const slots = cfg.cols * cfg.rows,
    sides = []
  for (let start = 0; start < pages.length; start += slots) {
    const side = Array(slots).fill(null)
    for (let i = 0; i < slots && start + i < pages.length; i++) {
      const vertical = cfg.order === 'columns' || cfg.order === 'columns-rtl'
      const row = vertical ? i % cfg.rows : Math.floor(i / cfg.cols)
      let col = vertical ? Math.floor(i / cfg.rows) : i % cfg.cols
      if (cfg.order === 'rows-rtl' || cfg.order === 'columns-rtl') col = cfg.cols - 1 - col
      side[row * cfg.cols + col] = pages[start + i]
    }
    sides.push(side)
  }
  return sides
}

export function printSides(sizes, cfg) {
  return arrangePages(cfg.pages, cfg).map((side) => {
    // Keep both sides of a folded sheet (and all sheets in a signature) the same size.
    const [w, h] = sizes[cfg.mode === 'single' ? side[0] : cfg.pages[0]]
    let [pw, ph] = cfg.paper === 'original' ? [w, h] : cfg.paper === 'letter' ? [612, 792] : [595.28, 841.89]
    const landscape =
      cfg.direction === 'auto'
        ? cfg.mode === 'booklet' || w * cfg.cols > h * cfg.rows
        : cfg.direction === 'landscape'
    if (pw > ph !== landscape) [pw, ph] = [ph, pw]
    const margin = Math.min((cfg.margin * 72) / 25.4, (Math.min(pw, ph) - 1) / 2)
    const cw = (pw - 2 * margin) / cfg.cols,
      ch = (ph - 2 * margin) / cfg.rows
    const cells = []
    side.forEach((page, slot) => {
      if (page == null) return
      const [width, height] = sizes[page]
      const normal = Math.min(cw / width, ch / height),
        turned = Math.min(cw / height, ch / width)
      const rotated = cfg.rotate && turned > normal
      let scale = rotated ? turned : normal
      if (cfg.mode === 'single') {
        if (cfg.scale === 'actual') scale = 1
        else if (cfg.scale === 'shrink') scale = Math.min(1, scale)
        else if (cfg.scale === 'custom') scale = cfg.percent / 100
      }
      cells.push({
        page,
        slot,
        x: margin + (slot % cfg.cols) * cw,
        y: margin + Math.floor(slot / cfg.cols) * ch,
        cw,
        ch,
        width: width * scale,
        height: height * scale,
        rotated,
        center: cfg.center,
        border: cfg.mode === 'multiple' && cfg.border,
      })
    })
    return { pw, ph, cells }
  })
}

export function appendPrintCell(sheet, side, cell, image) {
  const tile = sheet.ownerDocument.createElement('div')
  const bboxW = cell.rotated ? cell.height : cell.width,
    bboxH = cell.rotated ? cell.width : cell.height
  Object.assign(tile.style, {
    position: 'absolute',
    overflow: 'hidden',
    left: `${(100 * cell.x) / side.pw}%`,
    top: `${(100 * cell.y) / side.ph}%`,
    width: `${(100 * cell.cw) / side.pw}%`,
    height: `${(100 * cell.ch) / side.ph}%`,
  })
  Object.assign(image.style, {
    position: 'absolute',
    left: cell.center ? '50%' : `${(50 * bboxW) / cell.cw}%`,
    top: cell.center ? '50%' : `${(50 * bboxH) / cell.ch}%`,
    width: `${(100 * cell.width) / cell.cw}%`,
    height: `${(100 * cell.height) / cell.ch}%`,
    transform: `translate(-50%,-50%) rotate(${cell.rotated ? 90 : 0}deg)`,
  })
  tile.append(image)
  if (cell.border) {
    const outline = sheet.ownerDocument.createElement('div')
    Object.assign(outline.style, { position: 'absolute', inset: '0', border: '0.5pt solid #555' })
    tile.append(outline)
  }
  sheet.append(tile)
}

// Each mark uses the image's own coordinates, so it follows the source page through
// scaling, clipping and rotation. Booklet padding has no cell and receives no mark.
export function updateSideWatermarks(sheet, side, mark) {
  for (const [index, tile] of Array.from(sheet.children).entries()) {
    tile.querySelector('.pdf-watermark')?.remove()
    if (!mark) continue
    const { width, height } = side.cells[index]
    const doc = tile.ownerDocument,
      ns = 'http://www.w3.org/2000/svg'
    const svg = doc.createElementNS(ns, 'svg'),
      text = doc.createElementNS(ns, 'text')
    svg.classList.add('pdf-watermark')
    svg.setAttribute('viewBox', `0 0 ${width} ${height}`)
    svg.setAttribute('aria-hidden', 'true')
    const image = tile.firstElementChild
    svg.style.cssText = image.style.cssText
    svg.style.pointerEvents = 'none'
    svg.style.printColorAdjust = 'exact'
    const angle = (mark.angle * Math.PI) / 180,
      cos = Math.abs(Math.cos(angle)),
      sin = Math.abs(Math.sin(angle))
    const fontSize = Math.min(
      Math.min(width, height) * 0.11,
      (width * 0.85) / (mark.widthEm * cos + sin),
      (height * 0.85) / (mark.widthEm * sin + cos),
    )
    text.setAttribute('transform', `translate(${width / 2} ${height / 2}) rotate(${mark.angle})`)
    text.setAttribute('text-anchor', 'middle')
    text.setAttribute('dominant-baseline', 'central')
    text.setAttribute('font-family', 'sans-serif')
    text.setAttribute('font-size', fontSize)
    text.setAttribute('font-weight', '600')
    text.setAttribute('fill', mark.color)
    text.setAttribute('fill-opacity', mark.opacity)
    text.textContent = mark.text
    svg.append(text)
    image.after(svg)
  }
}
