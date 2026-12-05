import init, { PdfDocument, PdfMerge } from './engine/quireloft_pdf.js'
import moduleUrl from './engine/quireloft_pdf_bg.wasm?url'
import { offsets } from './matches.js'

let pdf,count,merge
const pages=new Map()

function renderPage({page,scale,pixelRatio}) {
  const bitmap=pdf.render_page(page,scale*pixelRatio)
  return {
    width: bitmap.width, height: bitmap.height,
    pixels: bitmap.into_rgba(),
  }
}

function find(page,query){
  let index=pages.get(page)
  if(!index){
    const glyphs=JSON.parse(pdf.text_positions(page))
    let text=''
    const ends=[]
    for(const [s] of glyphs){text+=s;ends.push(text.length)}
    index={glyphs,ends,text}
    pages.set(page,index)
    if(pages.size>24)pages.delete(pages.keys().next().value)
  }
  let i=0
  return offsets(index.text,query).map(at=>{
    while(index.ends[i]<=at)i++
    const boxes=[]
    for(let j=i;j<index.glyphs.length&&(j===0||index.ends[j-1]<at+query.length);j++){
      const [,x,y,w,h]=index.glyphs[j];if(w&&h)boxes.push([x,y,w,h])
    }
    return boxes
  })
}

self.onmessage = async ({ data: { id, action, args } }) => {
  try {
    let value
    switch (action) {
      case 'open':
        await init({ module_or_path: moduleUrl })
        pdf = new PdfDocument(args[0])
        value = count = pdf.open('')
        break
      case 'mergeAdd':
        if (!merge) { await init({module_or_path:moduleUrl}); merge = new PdfMerge() }
        value = merge.add(args[0]); break
      case 'mergeSave': value = merge.save(args[0]); break
      case 'unlock': value = count = pdf.open(args[0]); break
      case 'sizes': value=Array.from({length:count},(_,i)=>pdf.page_size(i));break
      case 'render': value = renderPage(args[0]); break
      case 'find': value = find(...args); break
      default: throw Error('未知的 PDF 操作。')
    }
    self.postMessage({ id, value }, value instanceof Uint8Array ? [value.buffer] : value?.pixels ? [value.pixels.buffer] : [])
  } catch (error) { self.postMessage({ id, error: String(error?.message ?? error) }) }
}
