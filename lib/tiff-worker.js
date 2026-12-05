import init, { TiffDocument } from './engine/quireloft_raster.js'
import moduleUrl from './engine/quireloft_raster_bg.wasm?url'

let tiff
self.onmessage = async ({ data: { id, action, args } }) => {
  try {
    if (action === 'open') {
      await init({ module_or_path: moduleUrl })
      const file = args[0],
        reader = new FileReaderSync()
      tiff = TiffDocument.openRanges(
        file.size,
        (offset, size) => new Uint8Array(reader.readAsArrayBuffer(file.slice(offset, offset + size)))
      )
      self.postMessage({ id, value: JSON.parse(tiff.info()) })
    } else if (action === 'plane') {
      const value = tiff.preview_plane(...args)
      self.postMessage({ id, value }, [value.buffer])
    } else throw Error('Unknown TIFF operation')
  } catch (error) {
    self.postMessage({ id, error: String(error?.message ?? error) })
  }
}
