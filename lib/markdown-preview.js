import MarkdownIt from 'markdown-it'
import { button, element } from './dom.js'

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
