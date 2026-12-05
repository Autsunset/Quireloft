import { ui } from './locale.js'
import { invoke, isTauri, Resource } from '@tauri-apps/api/core'
import { open, save, confirm as confirmDialog } from '@tauri-apps/plugin-dialog'
import { fileName } from './text.js'

export const desktop = isTauri()
const chunkSize = 1024 * 1024
const writing = new Set()
export const pathKey = path => navigator.userAgent.includes('Windows') ? path.replaceAll('/', '\\').toLowerCase() : path

export function browserSource(file) {
  return {
    file, name: file.name, size: file.size,
    read: async (start, end) => new Uint8Array(await file.slice(start, end).arrayBuffer()),
  }
}

export async function nativeSource(path) {
  const [rid, size, stamp] = await invoke('open_source', { path })
  const resource = new Resource(rid)
  const range = async (start, end) => new Uint8Array(await invoke('source_range', { rid, start, end }))
  return {
    rid, path, name: fileName(path), size, stamp, close: () => resource.close(),
    async read(start, end) {
      if (end - start <= chunkSize) return range(start, end)
      const bytes = new Uint8Array(end - start)
      for (let from = start; from < end; from += chunkSize) {
        bytes.set(await range(from, Math.min(from + chunkSize, end)), from - start)
      }
      return bytes
    },
  }
}

export const pickFiles = async (filters, multiple = true) => {
  const choice = await open({ multiple, title: ui('打开文件'), filters: filters.map(f => ({ ...f, name: ui(f.name) })) })
  return typeof choice === 'string' ? [choice] : choice
}
export const pickDestination = (defaultPath, filters) => save({ defaultPath, filters, title: ui('另存为') })
export const confirmDiscard = (question, okLabel = '放弃更改') => desktop
  ? confirmDialog(ui(question), { title: ui('页间'), kind: 'warning', okLabel: ui(okLabel), cancelLabel: ui('取消') })
  : window.confirm(ui(question))

export async function legacyEncoder(encoding) {
  if (encoding.startsWith('utf-')) return
  if (desktop) return async text => new Uint8Array(await invoke('encode_legacy', { text, encoding }))
  const { default: init, encode_legacy } = await import('./engine/quireloft_office.js')
  await init()
  return text => encode_legacy(text, encoding)
}

export async function writeParts(parts, source, name, path, expected, newOnly = false) {
  if (!desktop) {
    const pieces = []
    for await (const part of parts) pieces.push(part instanceof Uint8Array ? new Blob([part]) : source.file.slice(part.start, part.end))
    const blob = new Blob(pieces)
    const url = URL.createObjectURL(blob)
    const link = document.createElement('a')
    link.href = url
    link.download = name
    link.click()
    setTimeout(() => URL.revokeObjectURL(url), 30000)
    return new File([blob], name)
  }
  const key = pathKey(path)
  if (writing.has(key)) throw Error('此文件正在保存，请稍后重试。')
  writing.add(key)
  let output
  try {
    const rid = await invoke('begin_output', { path, expected: expected ?? null })
    output = new Resource(rid)
    for await (const part of parts) {
      if (part instanceof Uint8Array) {
        for (let start = 0; start < part.length; start += chunkSize) {
          await invoke('output_bytes', part.subarray(start, start + chunkSize), { headers: { 'x-output': String(rid) } })
        }
      } else if (part.office !== undefined) {
        await invoke('output_office', { rid, office:part.office, changes:part.changes })
      } else {
        await invoke('output_copy', { rid, source: source.rid, ...part })
      }
    }
    return await invoke('finish_output', { rid, newOnly })
  } finally {
    writing.delete(key)
    if (output) await output.close()
  }
}

