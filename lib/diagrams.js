import engineUrl from 'mermaid/dist/mermaid.min.js?url'

let renderer

// Keep the renderer in one offline sandbox. A diagram provides only text over
// its message port and the editor receives an SVG displayed as a static image.
async function connect() {
  const response = await fetch(engineUrl)
  if (!response.ok) throw Error('图表引擎加载失败。')
  const script = (await response.text()).replace(/<\/script/gi, '<\\/script')
  const frame = document.createElement('iframe')
  frame.setAttribute('sandbox', 'allow-scripts')
  frame.setAttribute('aria-hidden', 'true')
  frame.className = 'diagram-renderer'
  frame.tabIndex = -1
  const channel = new MessageChannel(), nonce = crypto.randomUUID()
  const init = `
    mermaid.initialize({startOnLoad:false,securityLevel:'strict',flowchart:{htmlLabels:false},htmlLabels:false,suppressErrorRendering:true});
    addEventListener('message',event=>{
      const port=event.ports[0];if(!port)return;
      port.onmessage=async({data:{id,source}})=>{
        try { const {svg}=await mermaid.render('diagram-'+id,source);port.postMessage({id,svg}); }
        catch(error){port.postMessage({id,error:String(error.message||error)});}
      };
      port.postMessage({ready:true});
    },{once:true});`
  frame.srcdoc = `<meta http-equiv="Content-Security-Policy" content="default-src 'none'; script-src 'nonce-${nonce}'; style-src 'unsafe-inline'; img-src data:; font-src data:"><body><script nonce="${nonce}">${script}</script><script nonce="${nonce}">${init}</script>`
  const port = channel.port1, pending = new Map()
  let sequence = 0
  await new Promise((resolve, reject) => {
    const timeout = setTimeout(() => { frame.remove(); port.close(); reject(Error('图表引擎未就绪。')) }, 15000)
    port.onmessage = ({ data }) => {
      if (data.ready) { clearTimeout(timeout); resolve(); return }
      const task = pending.get(data.id)
      if (!task) return
      pending.delete(data.id)
      if (data.error) task.reject(Error(data.error))
      else task.resolve(data.svg)
    }
    frame.onload = () => frame.contentWindow.postMessage(null, '*', [channel.port2])
    document.body.append(frame)
  })
  return source => new Promise((resolve, reject) => {
    const id = ++sequence
    pending.set(id, { resolve, reject })
    port.postMessage({ id, source })
  })
}

export async function drawDiagram(code) {
  try {
    renderer ??= connect().catch(error => { renderer = null; throw error })
    const render = await renderer
    if (!code.isConnected) return
    const svg = await render(code.textContent)
    if (!code.isConnected) return
    const image = document.createElement('img')
    image.alt = 'Mermaid 图表'
    image.className = 'mermaid-preview'
    image.src = 'data:image/svg+xml;charset=utf-8,' + encodeURIComponent(svg)
    code.parentElement.replaceWith(image)
  } catch (error) {
    if (code.isConnected) {
      const msg = document.createElement('small')
      msg.textContent = `图表无法显示 · ${error.message}`
      code.parentElement.after(msg)
    }
  }
}
