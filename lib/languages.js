import { languages } from './language-data.js'

const extensions = new Map(), names = new Map(), interpreters = new Map()
for (const [id, language] of Object.entries(languages)) {
  for (const [words, map] of [[language.extensions, extensions], [language.files, names], [language.interpreters, interpreters]]) {
    for (const word of (words ?? '').toLowerCase().split(' ').filter(Boolean)) map.set(word, id)
  }
}
export const sourceExtensions = [...extensions.keys()]
export function languageId(name, firstLine = '') {
  const base = name.toLowerCase()
  if (base.endsWith('.m') && /^\s*(?:%|function\b|classdef\b)/.test(firstLine)) return 'matlab'
  const id = names.get(base) ?? extensions.get(base.split('.').pop())
  if (id || !firstLine.startsWith('#!')) return id
  const words = firstLine.slice(2).split(/[\s/]+/)
  return words.map(word => interpreters.get(word.replace(/[\d.]+$/, ''))).find(Boolean)
}
