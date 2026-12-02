import { message } from './locale.js'
import { parser as jsonParser } from '@lezer/json'

import { button, element } from './dom.js'

const valueTypes = new Set(['Object', 'Array', 'String', 'Number', 'True', 'False', 'Null'])
const container = node => node.name === 'Array' || node.name === 'Object'
const itemNode = node => node && (valueTypes.has(node.name) || node.name === 'Property')
function sibling(node, direction) {
  let next = node?.[direction]
  while (next && !itemNode(next)) next = next[direction]
  return next
}

export function jsonPreview(doc, root, cursor, goTo) {
  const text = doc.toString()
  const tree = jsonParser.parse(text)
  root.replaceChildren()
  try { JSON.parse(text) } catch (error) {
    let pos = 0
    const walk = tree.cursor()
    do { if (walk.type.isError) { pos = walk.from; break } } while (walk.next())
    const box = element('div', 'notice')
    box.append(element('strong', '', `JSON 格式有误 · 第 ${doc.lineAt(pos).number} 行`),
      element('p', '', error.message), button('前往源码', () => goTo(pos, pos)))
    root.append(box)
    return
  }

  function makeRow(value, label, depth = 0) {
    const isGroup = container(value)
    const row = element('div', 'tree-node')
    const line = element('div', 'tree-line')
    const focus = value.from <= cursor && cursor < value.to
    const disclosure = button(isGroup ? '▸' : '·', () => expand(!open))
    disclosure.className = 'disclosure'
    disclosure.disabled = !isGroup
    disclosure.setAttribute('aria-label', message('展开或折叠 {0}', label))
    const key = element('span', 'tree-key', label)
    const raw = text.slice(value.from, Math.min(value.to, value.from + 180))
    const summary = isGroup ? (value.name === 'Array' ? '[…]' : '{…}') : raw + (value.to - value.from > 180 ? '…' : '')
    const content = element('span', `tree-value ${value.name.toLowerCase()}`, summary)
    const link = button('↗', () => goTo(value.from, value.to), '在源码中选中此节点')
    link.setAttribute('aria-label', message('定位源码 {0}', label))
    link.className = 'locate'
    line.append(disclosure, key, content, link)
    if (focus && !isGroup) line.classList.add('selected')
    const children = element('div', 'tree-children')
    let open = false, filled = false
    function fill() {
      // Keep large arrays navigable without mounting thousands of DOM nodes.
      let start = sibling(value.firstChild, 'nextSibling'), index = 0
      const target = focus ? value.childAfter(cursor) : null
      if (itemNode(target) && start && start.from < target.from) {
        while (start && start.from < target.from) { start = sibling(start, 'nextSibling'); index++ }
      }
      function show(first, firstIndex) {
        children.replaceChildren()
        if (firstIndex > 0) children.append(button('↑ 上一组', () => {
          let previous = first, n = firstIndex
          while (n > 0 && firstIndex - n < 64) { previous = sibling(previous, 'prevSibling'); n-- }
          show(previous, n)
        }))
        let node = first, n = firstIndex
        for (; node && n - firstIndex < 64; node = sibling(node, 'nextSibling'), n++) {
          if (node.name === 'Property') {
            const property = node.firstChild
            const key = text.slice(property.from, Math.min(property.to, property.from + 160))
            children.append(makeRow(node.lastChild, key, depth + 1))
          } else children.append(makeRow(node, `[${n}]`, depth + 1))
        }
        if (node) children.append(button('↓ 下一组', () => show(node, n)))
      }
      if (start) show(start, index)
    }
    function expand(next) {
      open = next
      disclosure.textContent = next ? '▾' : '▸'
      disclosure.setAttribute('aria-expanded', String(next))
      children.hidden = !next
      if (next && !filled) { filled = true; fill() }
    }
    row.append(line, children)
    if (isGroup) {
      key.onclick = () => expand(!open)
      expand(depth === 0 || (focus && depth < 40))
    }
    return row
  }
  root.append(makeRow(tree.topNode.firstChild, '$'))
}
