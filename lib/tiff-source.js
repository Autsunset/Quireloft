import { invoke, Resource } from '@tauri-apps/api/core'
import { DocumentWorker } from './document-worker.js'

export function tiffSource(source) {
  if (source.rid !== undefined) {
    let handle,
      closed = false
    return {
      async open() {
        const [rid, info] = await invoke('raster_open', { source: source.rid })
        handle = new Resource(rid)
        if (closed) {
          await handle.close()
          throw Error('文档已关闭。')
        }
        return JSON.parse(info)
      },
      plane: (series, c, z, t) => invoke('raster_plane', { rid: handle.rid, series, c, z, t }),
      close() {
        closed = true
        handle?.close().catch(() => {})
      },
    }
  }
  let worker,
    opened,
    closed = false
  function open() {
    if (closed) return Promise.reject(Error('文档已关闭。'))
    if (!worker) {
      worker = new DocumentWorker(
        new Worker(new URL('./tiff-worker.js', import.meta.url), { type: 'module' }),
        'TIFF'
      )
      opened = worker.call('open', [source.file])
    }
    return opened
  }
  function idle() {
    worker?.close()
    worker = null
    opened = null
  }
  return {
    open,
    async plane(...position) {
      await open()
      if (!worker) throw Error('文档已关闭。')
      return worker.call('plane', position)
    },
    idle,
    close() {
      closed = true
      idle()
    },
  }
}
