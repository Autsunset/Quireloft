import { encodings, endings, shortEncoding } from './text.js'
import { ui } from './locale.js'

export function setupFormatMenu(current, reopen, save) {
  const ending = document.getElementById('ending'),
    encoding = document.getElementById('encoding')
  const root = document.createElement('div'),
    sub = document.createElement('div')
  for (const menu of [root, sub]) {
    menu.className = 'format-menu'
    menu.setAttribute('role', 'menu')
    menu.hidden = true
    document.body.append(menu)
  }
  let anchor, target, parent

  function close(focus = false) {
    root.hidden = sub.hidden = true
    anchor?.setAttribute('aria-expanded', 'false')
    if (focus) anchor?.focus({ preventScroll: true })
    anchor = target = parent = null
  }

  function place() {
    const box = anchor.getBoundingClientRect()
    root.style.right = `${Math.max(6, innerWidth - box.right)}px`
    root.style.bottom = `${innerHeight - box.top + 3}px`
    if (sub.hidden) return
    const r = root.getBoundingClientRect(),
      width = sub.offsetWidth
    let x = r.left - width + 1
    if (x < 5) x = r.right + width < innerWidth - 5 ? r.right - 1 : Math.min(innerWidth - width - 5, r.left)
    sub.style.left = `${Math.max(5, x)}px`
    sub.style.bottom = root.style.bottom
  }

  function item(menu, label, action, checked, disabled = false) {
    const b = document.createElement('button')
    b.type = 'button'
    b.textContent = ui(label)
    b.setAttribute('aria-label', b.textContent)
    b.setAttribute('role', checked === undefined ? 'menuitem' : 'menuitemradio')
    if (checked !== undefined) b.setAttribute('aria-checked', String(checked))
    b.tabIndex = -1
    b.disabled = disabled
    b.onclick = action
    menu.append(b)
    return b
  }

  function choices(b, action, focus) {
    const { pane } = target
    parent?.setAttribute('aria-expanded', 'false')
    parent = b
    b.setAttribute('aria-expanded', 'true')
    sub.replaceChildren()
    sub.setAttribute('aria-label', b.textContent)
    const select = (value) => {
      const tab = target
      close(true)
      action(tab, value)
    }
    for (const [key, label] of Object.entries(encodings)) {
      item(sub, label, () => select(key), pane.format?.encoding === key)
    }
    if (action === reopen) {
      const hex = item(sub, '十六进制', () => select('hex'), !pane.format)
      hex.className = 'menu-divider'
    }
    sub.hidden = false
    place()
    const selected = sub.querySelector('[aria-checked=true]') ?? sub.firstElementChild
    if (focus) selected.focus({ preventScroll: true })
    selected.scrollIntoView({ block: 'nearest' })
  }

  function open(button) {
    if (anchor === button) {
      close(true)
      return
    }
    close()
    target = current()
    if (!target?.pane) return
    anchor = button
    button.setAttribute('aria-expanded', 'true')
    root.setAttribute('aria-label', button.getAttribute('aria-label'))
    root.replaceChildren()
    root.hidden = false
    const { pane } = target
    if (button === ending) {
      for (const [value, label] of Object.entries(endings)) {
        item(
          root,
          label,
          () => {
            close(true)
            pane.setFormat({ ending: value, mixed: false })
          },
          !pane.format.mixed && value === pane.format.ending
        )
      }
    } else {
      for (const [label, action, disabled] of [
        ['通过编码重新打开', reopen, !target.path && !target.diskFile],
        ['通过编码保存', save, !pane.format || !pane.canSave],
      ]) {
        const b = item(root, label, () => choices(b, action, true), undefined, disabled)
        b.setAttribute('aria-haspopup', 'menu')
        b.setAttribute('aria-expanded', 'false')
        b.onpointerenter = (e) => {
          if (!b.disabled && e.pointerType === 'mouse' && b !== parent) choices(b, action, false)
        }
      }
    }
    place()
    const first = root.querySelector('[aria-checked=true]') ?? root.querySelector('button:not(:disabled)')
    first?.focus({ preventScroll: true })
  }
  for (const b of [ending, encoding]) {
    b.onclick = () => open(b)
    b.onkeydown = (e) => {
      if (e.key === 'ArrowUp' || e.key === 'ArrowDown') {
        e.preventDefault()
        open(b)
      }
    }
  }
  for (const menu of [root, sub])
    menu.onkeydown = (e) => {
      const items = [...menu.querySelectorAll('button:not(:disabled)')]
      const i = items.indexOf(document.activeElement)
      if (e.key === 'Escape') close(true)
      else if (e.key === 'Tab') {
        close(true)
        return
      } else if (e.key === 'ArrowLeft' && menu === sub) {
        sub.hidden = true
        parent.setAttribute('aria-expanded', 'false')
        parent.focus()
        parent = null
      } else if (e.key === 'ArrowRight' && menu === root)
        document.activeElement.closest('[aria-haspopup]')?.click()
      else if (['ArrowDown', 'ArrowUp', 'Home', 'End'].includes(e.key)) {
        const next =
          e.key === 'Home'
            ? 0
            : e.key === 'End'
              ? items.length - 1
              : (i + (e.key === 'ArrowDown' ? 1 : -1) + items.length) % items.length
        items[next]?.focus()
      } else return
      e.preventDefault()
      e.stopPropagation()
    }
  document.addEventListener(
    'pointerdown',
    (e) => {
      if (anchor && ![root, sub, anchor].some((node) => node.contains(e.target))) close()
    },
    true
  )
  window.addEventListener('resize', () => {
    if (anchor) place()
  })
  return (tab) => {
    if (anchor && (tab !== target || tab?.saving || tab?.reopening)) close()
    const pane = tab?.pane,
      format = pane?.format
    const hex = !!pane?.bytes
    document.getElementById('text-controls').hidden = !format && !hex
    ending.hidden = !format
    if (!format && !hex) return
    encoding.textContent = format ? shortEncoding(format.encoding) : ui('十六进制')
    ending.textContent = format?.mixed ? ui('混合') : (endings[format?.ending] ?? '')
    ending.disabled = !pane.canSave || tab.saving || tab.reopening
    encoding.disabled = !!(tab.saving || tab.reopening) || (!pane.canSave && !tab.path && !tab.diskFile)
  }
}
