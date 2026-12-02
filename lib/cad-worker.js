import init, { preview_drawing } from './engine/quireloft_cad.js'
import moduleUrl from './engine/quireloft_cad_bg.wasm?url'

self.onmessage = async ({
  data: {
    id,
    args: [bytes, extension],
  },
}) => {
  let drawing
  try {
    await init({ module_or_path: moduleUrl })
    drawing = preview_drawing(bytes, extension)
    const meta = JSON.parse(drawing.metadata()),
      geometry = drawing.take_geometry()
    self.postMessage({ id, value: { ...meta, geometry } }, [geometry.buffer])
  } catch (error) {
    self.postMessage({ id, error: String(error.message ?? error) })
  } finally {
    drawing?.free()
  }
}
