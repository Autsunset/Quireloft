import { StreamLanguage } from '@codemirror/language'
import { languages } from './language-data.js'

const cache = new Map()

export function sourceLanguage(id) {
  if (!id || !languages[id]) return []
  if (cache.has(id)) return cache.get(id)
  const data = languages[id], words = new Map()
  const fold = word => data.fold ? word.toLowerCase() : word
  for (const [list, type] of [[data.keyword, 'keyword'], [data.builtin, 'variableName.standard']]) {
    for (const word of (list ?? '').split(' ')) if (word) words.set(fold(word), type)
  }
  const mode = StreamLanguage.define({
    name: data.name,
    startState: () => ({ end: '', style: '' }),
    token(stream, state) {
      if (state.end) {
        const at = stream.string.indexOf(state.end, stream.pos)
        if (at < 0) stream.skipToEnd()
        else { stream.pos = at + state.end.length; state.end = '' }
        return state.style
      }
      if (stream.eatSpace()) return null
      for (const [begin, end] of data.blocks ?? []) {
        if (stream.match(begin)) { state.end = end; state.style = 'comment'; return state.style }
      }
      for (const prefix of data.lines ?? []) {
        if (stream.match(prefix)) { stream.skipToEnd(); return 'comment' }
      }
      if (id === 'python' && stream.match(/^(?:'''|""")/)) {
        state.end = stream.current(); state.style = 'string'; return state.style
      }
      if (stream.match(/^(?:"(?:\\.|[^"\\])*"?|'(?:\\.|[^'\\])*'?|`(?:\\.|[^`\\])*`?)/)) return 'string'
      if (stream.match(/^<\/?[\w:.-]+/)) return 'tagName'
      if (stream.match(/^(?:0[xX][\da-fA-F_]+|\d[\d_]*(?:\.\d+)?)/)) return 'number'
      if (stream.match(/^[\p{L}_$][\p{L}\p{N}_$-]*/u)) {
        return words.get(fold(stream.current())) ?? (stream.match(/^\s*\(/, false) ? 'variableName.function' : stream.match(/^\s*[:=]/, false) ? 'propertyName' : null)
      }
      stream.next()
      return null
    },
  })
  cache.set(id, mode)
  return mode
}
