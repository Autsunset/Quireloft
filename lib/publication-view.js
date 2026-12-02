import { ui } from './locale.js'
import { button, element } from './dom.js'
import { grouped, offsets, textRange, scrollToRange } from './find-bar.js'

export class PublicationView {
  pages = []
  index = 0
  urls = []
  generation = 0
  constructor(pane) {
    this.pane = pane
    this.dom = element('section', 'office-pane')
    const nav = element('div', 'word-nav')
    this.prev = button('上一页', () => this.turn(this.index - 1))
    this.next = button('下一页', () => this.turn(this.index + 1))
    this.select = element('select')
    this.select.setAttribute('aria-label', '选择页面或章节')
    this.select.onchange = () => this.turn(Number(this.select.value))
    nav.append(this.prev, this.select, this.next)
    this.article = element('article', 'prose publication')
    this.dom.append(nav, this.article)
  }
  async load() {
    for (let i = 0; i < this.pane.info.count && !this.pane.disposed; i += 64) {
      this.pages.push(...await this.pane.worker.call('blocks', [i, 64]))
    }
    if (this.pane.disposed) return
    this.pages.forEach((p, i) => this.select.add(new Option(p.automatic_title ? ui(p.title) : p.title, i)))
    this.turn(0)
  }
  turn(index) {
    if (!this.pages[index]) return
    this.release()
    this.index = index
    this.prev.disabled = index === 0
    this.next.disabled = index + 1 === this.pages.length
    this.select.value = String(index)
    const page = this.pages[index]
    this.article.classList.toggle('slides', !!page.slide)
    const column = this.pageColumn(page,(node,path) => this.drawImage(node,path,this.generation))
    this.article.replaceChildren(column)
    this.article.scrollTop = 0
    this.pane.notify()
    this.pane.findBar?.show()
  }
  pageColumn(page,image) {
    const column = element('div', page.slide ? 'slide-paper' : 'reading-column')
    if (page.slide) {
      const { size: [w, h], shapes, background } = page.slide
      column.style.aspectRatio = `${w} / ${h}`
      if (background) column.style.backgroundColor = `#${background}`
      for (const shape of shapes) {
        const box = element('div', 'slide-shape'), [x, y, cx, cy] = shape.rect
        Object.assign(box.style, { left: `${x/w*100}%`, top: `${y/h*100}%`, width: `${cx/w*100}%`, height: `${cy/h*100}%`, fontSize: `${shape.font*12700/w*100}cqw` })
        if (shape.fill) box.style.backgroundColor = `#${shape.fill}`
        if (shape.color) box.style.color = `#${shape.color}`
        this.appendBlocks(box, page.blocks.slice(shape.from, shape.from + shape.count), shape.from, image)
        column.append(box)
      }
    } else {
      column.append(element('h1', '', page.automatic_title ? ui(page.title) : page.title))
      this.appendBlocks(column, page.blocks, 0, image)
      if (!page.blocks.length) column.append(element('p', 'library-hint', '此页没有可提取的文字或图片。'))
    }
    return column
  }
  async printTo(root,urls) {
    for (const page of this.pages) {
      const images=[]
      const column=this.pageColumn(page,(node,path) => images.push({node,path}))
      root.append(column)
      for (const {node,path} of images) {
        const bytes=await this.pane.worker.call('image',[path])
        const url=URL.createObjectURL(new Blob([bytes],{type:/\.svg$/i.test(path)?'image/svg+xml':''}))
        urls.push(url); node.src=url
      }
    }
  }
  localize() {
    this.pages.forEach((p, i) => { if (p.automatic_title && this.select.options[i]) this.select.options[i].textContent = ui(p.title) })
    const current = this.pages[this.index]
    const title = this.article.querySelector('.reading-column > h1:first-child')
    if (current?.automatic_title && title) title.textContent = ui(current.title)
  }
  appendBlocks(column, blocks, from, image) {
    let table
    for (const [i, block] of blocks.entries()) {
      let node
      if (block.row) {
        if (!table) { table = element('table'); column.append(table) }
        node = table.insertRow()
        for (const text of block.row) node.insertCell().textContent = text
      } else {
        table = null
        if (block.image) {
          node = element('img')
          node.alt = block.image.split('/').pop()
          image(node, block.image)
        } else node = element(block.heading ? 'h2' : 'p', '', block.heading ?? block.text)
        column.append(node)
      }
      node.dataset.block = from + i
    }
  }
  async drawImage(node, path, generation) {
    try {
      const bytes = await this.pane.worker.call('image', [path])
      if (generation !== this.generation) return
      const type = /\.svg$/i.test(path) ? 'image/svg+xml' : ''
      const url = URL.createObjectURL(new Blob([bytes], { type }))
      this.urls.push(url)
      node.src = url
    } catch { if (generation === this.generation) node.alt = `图片无法读取 · ${node.alt}` }
  }
  get location() { return `第 ${this.index + 1} / ${this.pages.length} 页` }
  findMatches(query) {
    const hits = []
    this.pages.forEach((page, index) => page.blocks.forEach((b, block) => {
      const list = offsets(b.heading ?? b.text ?? b.row?.join('') ?? '', query)
      if (list.length) hits.push({ page: index, block, offsets: list })
    }))
    return grouped(hits)
  }
  showMatch(query, results, i, reveal) {
    const hit = results.at(i)
    if (reveal && this.index !== hit.group.page) this.turn(hit.group.page)
    const ranges = []
    for (const group of results.groups.filter(g => g.page === this.index)) {
      const node = this.article.querySelector(`[data-block="${group.block}"]`)
      for (const pos of group.offsets) {
        const range = textRange(node, pos, pos + query.length), current = group === hit.group && pos === hit.offset
        ranges.push([range, current])
        if (reveal && range && current) scrollToRange(range, this.article)
      }
    }
    this.pane.findBar.highlights(ranges)
  }
  release() { this.generation++; this.urls.forEach(url => URL.revokeObjectURL(url)); this.urls = [] }
  destroy() { this.release() }
}
