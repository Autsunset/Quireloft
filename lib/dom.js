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
