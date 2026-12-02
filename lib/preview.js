import { message } from './locale.js'
import MarkdownIt from 'markdown-it'
import { parser as jsonParser } from '@lezer/json'

export function element(tag, className, text) {
  const node = document.createElement(tag)
  if (className) node.className = className
  if (text !== undefined) node.textContent = text
  return node
}

export function button(text, action, title = '') {
  const node = element('button', '', text)
  node.type = 'button'
  if (title) node.title = title
  node.onclick = action
  return node
}

const md = new MarkdownIt({ html: false })
md.inline.ruler.before('escape', 'tex-delimiters', (state, silent) => {
  const start = state.pos, text = state.src
  const open = ['\\(', '\\[', '$$', '$'].find(mark => text.startsWith(mark, start))
  if (!open) return false
  const close = ({ '\\(': '\\)', '\\[': '\\]' })[open] ?? open
  let end = text.indexOf(close, start + open.length)
  while (end > start && text[end - 1] === '\\') end = text.indexOf(close, end + close.length)
  if (end <= start + open.length) return false
  if (!silent) state.push('text', '', 0).content = text.slice(start, end + close.length)
  state.pos = end + close.length
  return true
})
md.renderer.rules.image = (tokens, index) => md.utils.escapeHtml(tokens[index].content)

export function markdownPreview(doc, article, outline, tabId, jumpToLine) {
  const source = doc.toString(), tokens = md.parse(source, {})
  const headings = []
  for (let i = 0; i < tokens.length; i++) {
    const token = tokens[i]
    if (token.type !== 'heading_open') continue
    const id = `${tabId}-heading-${headings.length}`
    token.attrSet('id', id)
    const label = tokens[i + 1].children?.map(t => t.content).join('') || tokens[i + 1].content
    headings.push({ id, label, level: Number(token.tag[1]), line: token.map[0] + 1 })
  }
  const top = article.scrollTop
  const column = element('div', 'reading-column')
  column.innerHTML = md.renderer.render(tokens, md.options, {})
  article.replaceChildren(column)
  for (const code of column.querySelectorAll('pre > code.language-mermaid')) {
    import('./diagrams.js').then(m => m.drawDiagram(code))
  }
  if (source.includes('$') || source.includes('\\(') || source.includes('\\[')) {
    import('./typeset.js').then(m => m.typesetMath(column)).catch(() => {})
  }
  article.scrollTop = top
  outline.replaceChildren()
  if (headings.length) {
    outline.append(element('h2', '', '文档目录'))
    for (const { id, label, level, line } of headings) {
      const item = button(label || '无标题', () => {
        const heading = document.getElementById(id)
        if (heading) article.scrollTop += heading.getBoundingClientRect().top - article.getBoundingClientRect().top - 20
        jumpToLine(line)
      })
      item.style.setProperty('--depth', Math.min(3, level - 1))
      outline.append(item)
    }
  }
  return headings.length
}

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
