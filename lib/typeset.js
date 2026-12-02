import { invoke } from '@tauri-apps/api/core'
import { desktop } from './files.js'

export async function latexMarkdown(text) {
  if (desktop) return JSON.parse(await invoke('latex_markdown', { text }))
  const { default: init, latex_markdown } = await import('./engine/quireloft_office.js')
  await init()
  return JSON.parse(latex_markdown(text))
}

export async function typesetMath(column) {
  const [{ default: render }] = await Promise.all([import('katex/contrib/auto-render'), import('katex/dist/katex.min.css')])
  if (!column.isConnected) return
  render(column, {
    delimiters: [{left:'$$',right:'$$',display:true},{left:'\\[',right:'\\]',display:true},{left:'\\(',right:'\\)',display:false},{left:'$',right:'$',display:false}],
    throwOnError: false, trust: false,
  })
}
