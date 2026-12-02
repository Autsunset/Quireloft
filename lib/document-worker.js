export class DocumentWorker {
  pending = new Map()
  id = 0

  constructor(worker, format) {
    this.worker = worker
    worker.onmessage = ({ data }) => {
      const request = this.pending.get(data.id)
      if (!request) return
      this.pending.delete(data.id)
      if (data.error) request.reject(Error(data.error))
      else request.resolve(data.value)
    }
    worker.onerror = event => this.close(event.message || `内置 ${format} 引擎加载失败。`)
  }

  call(action, args = [], transfer = []) {
    if (this.closed) return Promise.reject(Error(this.closed))
    const id = ++this.id
    return new Promise((resolve, reject) => {
      this.pending.set(id, { resolve, reject })
      try { this.worker.postMessage({ id, action, args }, transfer) }
      catch (error) { this.pending.delete(id); reject(error) }
    })
  }

  async open(source, extension) {
    const bytes = await source.read(0, source.size)
    return this.call('open', [bytes, extension], [bytes.buffer])
  }

  close(reason = '文档已关闭。') {
    this.closed = reason
    this.worker.terminate()
    for (const request of this.pending.values()) request.reject(Error(reason))
    this.pending.clear()
  }
}
