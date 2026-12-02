import init, { OfficeFile } from './engine/quireloft_office.js'
import moduleUrl from './engine/quireloft_office_bg.wasm?url'

let book
self.onmessage = async ({ data: { id, action, args } }) => {
  try {
    let value
    switch (action) {
      case 'open':
        await init({ module_or_path: moduleUrl })
        book = new OfficeFile(args[0], args[1])
        value = JSON.parse(book.info())
        break
      case 'blocks': value = JSON.parse(book.blocks(...args)); break
      case 'image': value = book.image(...args); break
      case 'grid': value = JSON.parse(book.viewport(...args)); break
      case 'find': value = JSON.parse(book.search_sheet(...args)); break
      case 'save': value = book.export(...args); break
      default: throw Error('未知的 Office 操作。')
    }
    self.postMessage({ id, value }, value instanceof Uint8Array ? [value.buffer] : [])
  } catch (error) { self.postMessage({ id, error: String(error?.message ?? error) }) }
}
