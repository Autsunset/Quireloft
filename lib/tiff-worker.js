import init, { TiffDocument } from './engine/quireloft_raster.js'
import moduleUrl from './engine/quireloft_raster_bg.wasm?url'

let tiff
self.onmessage = async ({ data: { id, action, args } }) => {
  try {
    if (action === 'open') {
      await init({ module_or_path: moduleUrl })
      tiff = new TiffDocument(args[0])
      self.postMessage({ id, value: tiff.pages() })
    } else if (action === 'render') {
      const page = tiff.render(args[0])
      try {
        const pixels = page.pixels()
        self.postMessage({ id, value: { width: page.width, height: page.height, pixels } }, [pixels.buffer])
      } finally { page.free() }
    } else throw Error('Unknown TIFF operation')
  } catch (error) { self.postMessage({ id, error: String(error?.message ?? error) }) }
}
