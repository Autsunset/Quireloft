import { button, element, svgIcon } from './dom.js'

export class Workspace {
  groups = new Set()

  constructor(root, strip, tabs, activate, pickSplit) {
    this.root = root
    this.strip = strip
    this.tabs = tabs
    this.activate = activate
    this.pickSplit = pickSplit
    this.preview = element('div', 'dock-preview')
    this.preview.hidden = true
    document.body.append(this.preview)
    strip.addEventListener('pointerdown', event => this.dragTab(event))
    for (const type of ['pointerdown', 'focusin']) root.addEventListener(type, event => {
      const group = event.target.closest('.workspace-group')?.group
      if (group?.current) activate(group.current, false)
    }, true)
  }

  group() {
    const node = element('section', 'workspace-group')
    const caption = element('div', 'group-caption')
    const title = element('span', 'group-title')
    const grip = element('button', 'group-grip')
    grip.type = 'button'
    grip.title = '按住拖动窗格，放到中央交换位置，放到边缘重新分屏'
    grip.setAttribute('aria-label', '移动窗格')
    grip.onpointerdown = event => {
      if (!this.zoomed) this.drag(event, grip, null, group)
    }
    grip.onkeydown = event => {
      const keys = ['ArrowLeft','ArrowUp','ArrowRight','ArrowDown']
      if (!keys.includes(event.key) || this.zoomed) return
      event.preventDefault()
      const groups = [...this.root.querySelectorAll('.workspace-group')].map(node => node.group)
      const next = groups[groups.indexOf(group) + (keys.indexOf(event.key) < 2 ? -1 : 1)]
      if (next) { this.moveGroup(group, next, 'center'); grip.focus() }
    }
    const zoom = button('', () => this.zoom(this.zoomed === group ? null : group))
    zoom.className = 'zoom-group'
    zoom.append(
      svgIcon('M15 3h6v6M9 21H3v-6M21 3l-7 7M3 21l7-7', 13, 'ql-icon icon-expand'),
      svgIcon('M4 14h6v6M20 10h-6V4M14 10l7-7M10 14l-7 7', 13, 'ql-icon icon-shrink')
    )
    const close = button('', () => this.closeGroup(group))
    close.className = 'close-tab'
    close.append(svgIcon('M6 6l12 12M18 6 6 18', 13))
    for (const [control, label] of [[zoom, '放大窗格'], [close, '收起窗格']]) {
      control.title = label
      control.setAttribute('aria-label', label)
    }
    const tools = element('div', 'group-tools')
    for (const [side, text, iconPath] of [
      ['right','左右分屏','M4 5a2 2 0 0 1 2-2h12a2 2 0 0 1 2 2v14a2 2 0 0 1-2 2H6a2 2 0 0 1-2-2V5Zm8-2v18'],
      ['bottom','上下分屏','M4 5a2 2 0 0 1 2-2h12a2 2 0 0 1 2 2v14a2 2 0 0 1-2 2H6a2 2 0 0 1-2-2V5Zm0 7h16'],
    ]) {
      const split = button('', async () => {
        const other = this.tabs.find(t => t.group === group && t !== group.current) ?? await this.pickSplit()
        if (other && (other.group !== group || this.tabs.some(t => t !== other && t.group === group))) this.move(other, group, side)
      }, text)
      split.className = `split-group ${side}`
      split.append(svgIcon(iconPath, 13))
      split.setAttribute('aria-label', text)
      tools.append(split)
    }
    tools.append(zoom, close)
    caption.append(title, grip, tools)
    const body = element('div', 'group-body')
    node.append(caption, body)
    const group = { node, title, zoom, body, current: null }
    node.group = group
    this.groups.add(group)
    return group
  }

  add(tab, near) {
    const group = near?.group ?? this.groups.values().next().value ?? this.group()
    if (!group.node.parentNode) this.root.append(group.node)
    tab.group = group
    group.body.append(tab.slot)
  }

  show(tab) {
    const group = tab.group
    if (this.zoomed && this.zoomed !== group) this.zoom(null)
    if (group.current && group.current !== tab) group.current.slot.hidden = true
    group.current = tab
    tab.slot.hidden = false
    this.update(tab)
  }

  update(active) {
    this.root.classList.toggle('multi-pane', this.groups.size > 1)
    for (const group of this.groups) {
      group.node.classList.toggle('focused', group === active?.group)
      group.title.textContent = group.current?.name ?? ''
    }
  }

  zoom(group) {
    if (group && this.groups.size < 2) return
    this.zoomed = group
    for (const node of this.root.querySelectorAll('.zoom-hidden, .zoom-parent')) node.classList.remove('zoom-hidden', 'zoom-parent')
    for (const g of this.groups) {
      const label = g === group ? '还原窗格' : '放大窗格'
      g.zoom.title = label
      g.zoom.setAttribute('aria-label', label)
      g.zoom.setAttribute('aria-pressed', String(g === group))
    }
    for (let node = group?.node; node?.parentElement.classList.contains('workspace-split'); node = node.parentElement) {
      const parent = node.parentElement
      parent.classList.add('zoom-parent')
      for (const child of parent.children) if (child !== node) child.classList.add('zoom-hidden')
    }
    if (group?.current) this.activate(group.current, false)
    for (const tab of this.tabs) tab.pane?.setVisible?.(!document.hidden && tab.group?.current === tab && (!group || tab.group === group))
  }

  closeGroup(group) {
    if (this.groups.size < 2 || !this.groups.has(group)) return
    this.zoom(null)
    const split = group.node.parentElement
    const adjacent = split.firstElementChild === group.node ? split.lastElementChild : split.firstElementChild
    const target = adjacent.group ?? adjacent.querySelector('.workspace-group').group
    const current = target.current
    for (const tab of this.tabs.filter(t => t.group === group)) {
      tab.pane?.flush()
      tab.group = target
      tab.slot.hidden = true
      target.body.append(tab.slot)
    }
    this.groups.delete(group)
    this.collapse(group.node)
    this.activate(current)
  }

  collapse(node) {
    const split = node.parentElement
    if (split === this.root) { node.remove(); return }
    const sibling = node === split.firstElementChild ? split.lastElementChild : split.firstElementChild
    split.replaceWith(sibling)
  }

  moveGroup(group, target, side) {
    if (group === target || !this.groups.has(group) || !this.groups.has(target)) return
    if (side === 'center') {
      const marker = document.createComment('pane')
      group.node.replaceWith(marker)
      target.node.replaceWith(group.node)
      marker.replaceWith(target.node)
    } else {
      this.collapse(group.node)
      this.dock(group, target, side)
    }
    this.activate(group.current)
  }

  dock(group, target, side) {
    const horizontal = side === 'left' || side === 'right'
    const split = element('div', `workspace-split ${horizontal ? 'horizontal' : 'vertical'}`)
    const divider = this.divider(split, horizontal)
    target.node.replaceWith(split)
    if (side === 'left' || side === 'top') split.append(group.node, divider, target.node)
    else split.append(target.node, divider, group.node)
  }

  leave(tab, index=this.tabs.indexOf(tab)) {
    const group = tab.group
    tab.group = null
    if (group.current === tab) {
      group.current = this.tabs.slice(index).find(other=>other.group===group)
        ?? this.tabs.slice(0,index).findLast(other=>other.group===group) ?? null
      if (group.current) group.current.slot.hidden = false
    }
    if (!group.current) {
      if (this.zoomed) this.zoom(null)
      this.groups.delete(group)
      this.collapse(group.node)
    }
    return group.current ?? this.groups.values().next().value?.current
  }

  move(tab, target, side) {
    if (!this.groups.has(target) || tab.disposed) return
    if (this.zoomed) this.zoom(null)
    if (tab.group === target && (side === 'center' || !this.tabs.some(t => t !== tab && t.group === target))) {
      this.activate(tab)
      return
    }
    this.leave(tab)
    let destination = target
    if (side !== 'center') {
      destination = this.group()
      this.dock(destination, target, side)
    }
    tab.group = destination
    destination.body.append(tab.slot)
    this.activate(tab)
  }

  divider(split, horizontal) {
    const divider = element('div', 'pane-divider')
    divider.tabIndex = 0
    divider.setAttribute('role', 'separator')
    divider.setAttribute('aria-label', '调整分屏大小')
    divider.setAttribute('aria-orientation', horizontal ? 'vertical' : 'horizontal')
    const set = value => {
      value = Math.max(5, Math.min(95, value))
      split.style.setProperty('--first', `${value}fr`)
      split.style.setProperty('--second', `${100 - value}fr`)
      divider.setAttribute('aria-valuenow', String(Math.round(value)))
    }
    set(50)
    divider.onkeydown = event => {
      const keys = horizontal ? ['ArrowLeft','ArrowRight'] : ['ArrowUp','ArrowDown']
      if (!keys.includes(event.key)) return
      event.preventDefault()
      set(Number(divider.getAttribute('aria-valuenow')) + (event.key === keys[0] ? -5 : 5))
    }
    divider.onpointerdown = event => {
      if (event.button !== 0) return
      event.preventDefault()
      divider.setPointerCapture(event.pointerId)
      divider.onpointermove = e => {
        const r = split.getBoundingClientRect()
        set(100 * (horizontal ? (e.clientX - r.left) / r.width : (e.clientY - r.top) / r.height))
      }
      divider.onlostpointercapture = () => { divider.onpointermove = null }
    }
    divider.ondblclick = () => set(50)
    return divider
  }

  destination(x, y, tab, movingGroup) {
    const hit = document.elementFromPoint(x, y)
    if (tab && hit?.closest('.tab-strip')) {
      const r = this.strip.getBoundingClientRect()
      if (x < r.left + 22) this.strip.scrollLeft -= 24
      if (x > r.right - 22) this.strip.scrollLeft += 24
      const before = this.tabs.find(other => {
        if (other === tab) return false
        const b = other.holder.getBoundingClientRect()
        return x < b.left + b.width / 2
      })
      const pos = before?.holder.getBoundingClientRect().left ?? this.strip.lastElementChild.getBoundingClientRect().right
      return { before, reorder: true, rect: [Math.min(r.right - 2, Math.max(r.left, pos)), r.top + 4, 3, r.height - 8] }
    }
    const group = hit?.closest('.workspace-group')?.group
    if (!group || group === movingGroup) return null
    const r = group.node.getBoundingClientRect()
    const dx = (x - r.left) / r.width, dy = (y - r.top) / r.height
    const edges = [[dx,'left'], [1-dx,'right'], [dy,'top'], [1-dy,'bottom']].sort((a,b) => a[0]-b[0])
    const side = edges[0][0] < .30 ? edges[0][1] : 'center'
    if (group === tab?.group && (side === 'center' || !this.tabs.some(t => t !== tab && t.group === group))) return null
    const halfW = ['left','right'].includes(side), halfH = ['top','bottom'].includes(side)
    return { group, side, rect: [r.left + (side === 'right' ? r.width / 2 : 0), r.top + (side === 'bottom' ? r.height / 2 : 0), r.width / (halfW ? 2 : 1), r.height / (halfH ? 2 : 1)] }
  }

  dragTab(event) {
    const label = event.target.closest('.tab')
    if (label) this.drag(event, label, this.tabs.find(t => t.label === label))
  }

  drag(event, label, tab, group) {
    if (event.button !== 0 || !event.isPrimary) return
    const source = tab?.holder ?? group.node
    const { pointerId, clientX, clientY } = event
    let dragging = false
    const move = e => {
      if (e.pointerId !== pointerId) return
      if (!dragging && Math.hypot(e.clientX-clientX, e.clientY-clientY) < 6) return
      dragging = true
      document.body.classList.add('dragging-tab')
      source.classList.add('drag-source')
      const dest = this.destination(e.clientX, e.clientY, tab, group)
      this.preview.hidden = !dest
      if (dest) {
        const [x,y,w,h] = dest.rect
        Object.assign(this.preview.style, { left:`${x}px`, top:`${y}px`, width:`${w}px`, height:`${h}px` })
        this.preview.classList.toggle('insertion', !!dest.reorder)
      }
    }
    const finish = (e, drop) => {
      if (e.pointerId !== undefined && e.pointerId !== pointerId) return
      label.removeEventListener('pointermove', move)
      label.removeEventListener('pointerup', up)
      label.removeEventListener('lostpointercapture', cancel)
      window.removeEventListener('keydown', escape, true)
      if (label.hasPointerCapture(pointerId)) label.releasePointerCapture(pointerId)
      this.preview.hidden = true
      document.body.classList.remove('dragging-tab')
      source.classList.remove('drag-source')
      if (!dragging) return
      const suppress = click => { click.preventDefault(); click.stopImmediatePropagation() }
      label.addEventListener('click', suppress, {capture:true, once:true})
      setTimeout(() => label.removeEventListener('click', suppress, true), 0)
      const dest = drop && this.destination(e.clientX, e.clientY, tab, group)
      if (dest?.reorder) {
        this.tabs.splice(this.tabs.indexOf(tab), 1)
        this.tabs.splice(dest.before ? this.tabs.indexOf(dest.before) : this.tabs.length, 0, tab)
        this.strip.insertBefore(tab.holder, dest.before?.holder ?? null)
        this.activate(tab)
      } else if (dest && group) this.moveGroup(group, dest.group, dest.side)
      else if (dest) this.move(tab, dest.group, dest.side)
    }
    const up = e => finish(e, true), cancel = e => finish(e, false)
    const escape = e => { if (e.key === 'Escape') { e.preventDefault(); cancel(e) } }
    label.setPointerCapture(pointerId)
    label.addEventListener('pointermove', move)
    label.addEventListener('pointerup', up)
    label.addEventListener('lostpointercapture', cancel)
    window.addEventListener('keydown', escape, true)
  }
}
