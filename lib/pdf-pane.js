import { DocumentWorker } from './document-worker.js'
import { button, element, svgIcon } from './dom.js'
import { PageZoom } from './page-zoom.js'
import { grouped } from './matches.js'
import { ui } from './locale.js'
import {canvasBlob,pageCanvas} from './pdf-tools.js'
import {appendPrintCell, updateSideWatermarks} from './pdf-imposition.js'

export class PdfPane {
  mode = 'read'
  details = 'PDF · 只读'
  page = 0
  count = 0

  static async open(tab, notify, attach) {
    const pane = new PdfPane(tab, notify)
    attach(pane)
    const count = await pane.worker.open(tab.source)
    if (pane.disposed) return
    if (count) await pane.showPages(count)
    else pane.askPassword()
  }

  constructor(tab, notify) {
    this.tab = tab
    this.notify = notify
    this.worker = this.newWorker()
    this.dom = element('section', 'pdf-pane')
    this.nav = element('div', 'word-nav')
    this.nav.hidden = true
    this.prev = button('上一页', () => this.turn(this.page - 1))
    this.next = button('下一页', () => this.turn(this.page + 1))
    this.field = element('input', 'page-field')
    this.field.type = 'number'
    this.field.min = '1'
    this.field.setAttribute('aria-label', '跳到 PDF 页')
    this.field.onchange = () => this.turn(this.field.valueAsNumber - 1)
    this.field.onkeydown = event => { if (event.key === 'Enter') this.field.blur() }
    this.total = element('span')
    this.scroll = element('div', 'pdf-scroll')
    this.zoom=new PageZoom(this.scroll,true,point=>this.layout(point))
    const print = () => window.dispatchEvent(new Event('quireloft-print'))
    const exportPages = async mode => {
      const {openPdfExport}=await import('./pdf-export.js')
      if(!this.disposed) openPdfExport(this,mode)
    }
    const tool = (label, icon, action) => {
      const control = button(label,action)
      control.className = 'pdf-tool-button'
      control.prepend(svgIcon(icon,16))
      return control
    }
    this.nav.append(this.prev,this.field,this.total,this.next,this.zoom.select,
      tool('文档拆分','M4 5h7v14H4zM15 5h5v14h-5M13 2v2m0 3v2m0 3v2m0 3v2m0 2v1',()=>exportPages('split')),
      tool('文档合并','M4 3h11v3M4 3v14h3M8 7h12v14H8zM11 14h6m-3-3v6',async()=>{const {openMerge}=await import('./pdf-merge.js');if(!this.disposed)await openMerge(this)}),
      tool('输出为图片','M3 4h18v16H3zM4 17l5-6 4 4 3-3 5 5M16 8h.1',()=>exportPages('image')),
      tool('打印','M7 8V3h10v5M7 17H4V9h16v8h-3M7 14h10v7H7zM17 11h1',print))
    this.scroll.addEventListener('contextmenu', event => {
      if (!this.count || event.shiftKey) return
      event.preventDefault()
      this.menu?.remove()
      const menu = this.menu = element('div', 'format-menu pdf-context')
      menu.setAttribute('role','menu')
      const close = () => menu.remove()
      const item = button(ui('打印'), () => { close(); print() })
      item.setAttribute('role','menuitem')
      menu.append(item)
      menu.onfocusout = close
      menu.onkeydown = e => { if (e.key === 'Escape') { close(); this.scroll.focus() } }
      this.dom.append(menu)
      menu.style.left = `${Math.max(0,Math.min(event.clientX,innerWidth-menu.offsetWidth))}px`
      menu.style.top = `${Math.max(0,Math.min(event.clientY,innerHeight-menu.offsetHeight))}px`
      item.focus({preventScroll:true})
    })
    this.scroll.tabIndex=0
    this.scroll.setAttribute('aria-label','PDF 阅读区')
    this.scroll.onkeydown=e=>{
      if(e.target!==this.scroll || e.ctrlKey || e.metaKey || e.altKey)return
      if(e.key==='ArrowLeft'||e.key==='ArrowRight'){e.preventDefault();this.turn(this.page+(e.key==='ArrowLeft'?-1:1))}
    }
    this.notice=element('p','pdf-notice','正在打开 PDF…');this.notice.setAttribute('role','status')
    this.stack=element('div','pdf-stack')
    this.scroll.append(this.notice,this.stack);this.dom.append(this.nav,this.scroll)
    this.rendered=new Map();this.pending=new Set();this.layoutVersion=0
    this.scroll.addEventListener('scroll',()=>this.schedule(),{passive:true})
    this.resize=new ResizeObserver(()=>this.layout());this.resize.observe(this.scroll)
  }

  newWorker() {
    return new DocumentWorker(new Worker(new URL('./pdf-worker.js', import.meta.url), { type: 'module' }), 'PDF')
  }
  setVisible(visible) {
    if (this.visible === visible) return
    this.visible = visible
    clearTimeout(this.releaseTimer)
    clearTimeout(this.bitmapTimer)
    if (visible) {
      if (this.count && !this.worker) this.reopening = this.restoreWorker()
      else this.layout()
      return
    }
    this.bitmapTimer = setTimeout(() => {
      if (this.visible || this.disposed) return
      this.pending.clear()
      for (const {canvas,paper} of this.rendered.values()) { canvas.width=canvas.height=0; paper.remove() }
      this.rendered.clear()
    }, 1000)
    this.scheduleRelease()
  }
  scheduleRelease() {
    clearTimeout(this.releaseTimer)
    if (this.visible !== false || !this.count || this.encrypted) return
    this.releaseTimer=setTimeout(()=>{
      if (this.disposed || this.visible || (this.findBar && !this.findBar.dom.hidden)) return
      this.worker?.close(); this.worker=null
    },15000)
  }
  async restoreWorker() {
    const worker=this.worker=this.newWorker()
    this.restoring=true
    try {
      const count=await worker.open(this.tab.source)
      if (this.worker!==worker || this.disposed) return
      if (count!==this.count) throw Error('读取期间源文件发生变化，请重新打开。')
      this.notice.hidden=true; this.layout()
    } catch(error) {
      if(this.worker===worker&&!this.disposed){worker.close();this.worker=null;this.notice.hidden=false;this.notice.textContent=String(error.message??error)}
    } finally { if(this.worker===worker){this.restoring=false;this.schedule();this.scheduleRelease()} }
  }
  askPassword() {
    this.encrypted=true
    const form = element('form', 'pdf-password')
    const label = element('label', '', '这份 PDF 需要密码')
    const field = element('input')
    field.type = 'password'
    field.autocomplete = 'current-password'
    label.append(field)
    const submit = element('button', 'primary', '打开文档')
    const message = element('p')
    message.setAttribute('role', 'alert')
    form.append(label, submit, message)
    this.notice.hidden = true
    this.scroll.append(form)
    if (!this.tab.slot.hidden) field.focus()
    form.onsubmit = async event => {
      event.preventDefault()
      if (submit.disabled) return
      submit.disabled = true
      try {
        const count = await this.worker.call('unlock', [field.value])
        if (this.disposed) return
        if (count) { form.remove(); await this.showPages(count) }
        else { message.textContent = '密码不正确，请重试。'; field.select() }
      } catch (error) { message.textContent = error.message }
      finally { submit.disabled = false }
    }
  }

  async showPages(count){
    this.sizes=await this.worker.call('sizes')
    if(this.disposed)return
    this.count=count;this.nav.hidden=false;this.notice.hidden=true
    this.field.max=String(count);this.total.textContent=`/ ${count} 页`
    this.layout();this.syncPage(0);this.scheduleRelease()
  }
  pageAt(y){
    let low=0,high=this.frames.length-1
    while(low<high){const mid=Math.floor((low+high+1)/2);if(this.frames[mid].top<=y)low=mid;else high=mid-1}
    return low
  }
  layout(point){
    if(!this.count || this.disposed || this.tab.slot.hidden || !this.scroll.clientWidth)return
    const width=Math.max(1,this.scroll.clientWidth-32),height=Math.max(1,this.scroll.clientHeight-32)
    const zoom=this.zoom.select.value, dpr=window.devicePixelRatio||1
    const key=[width,height,zoom,dpr].join('/')
    if(key===this.layoutKey){this.schedule();return}
    const y=point?.y??0,x=point?.x??0,old=this.frames
    const index=old?this.pageAt(this.scroll.scrollTop+y-16):0,prior=old?.[index]
    const offset=prior?(this.scroll.scrollTop+y-16-prior.top)/prior.height:0
    const dx=prior?(this.scroll.scrollLeft+x-16-prior.left)/prior.width:0
    this.layoutKey=key;let top=0,maxWidth=width
    this.frames=this.sizes.map(([w,h])=>{
      const scale=zoom==='width'?width/w:zoom==='page'?Math.min(width/w,height/h):Number(zoom)*96/72
      const frame={top,width:w*scale,height:h*scale,scale};top+=frame.height+16;maxWidth=Math.max(maxWidth,frame.width);return frame
    })
    for(const f of this.frames)f.left=(maxWidth-f.width)/2
    Object.assign(this.stack.style,{height:`${top-16}px`,width:`${maxWidth}px`})
    for(const [page,item] of this.rendered)this.place(item,this.frames[page])
    const f=this.frames[index];this.zoom.actual=f.scale*72/96
    if(prior)this.scroll.scrollTo(point?16+f.left+dx*f.width-x:this.scroll.scrollLeft,16+f.top+offset*f.height-y)
    clearTimeout(this.zoomTimer)
    if(point){
      this.zoomTimer=setTimeout(()=>{
        this.zoomTimer=0
        if(this.disposed)return
        this.layoutVersion++
        for(const item of this.rendered.values())item.version=-1
        this.schedule()
      },80)
    }else{
      this.zoomTimer=0
      this.layoutVersion++
      for(const item of this.rendered.values())item.version=-1
      this.schedule()
    }
  }
  place(item,f){Object.assign(item.paper.style,{left:`${f.left}px`,top:`${f.top}px`,width:`${f.width}px`,height:`${f.height}px`})}
  syncPage(page){
    this.page=page
    if(document.activeElement!==this.field)this.field.value=String(page+1)
    this.prev.disabled=page===0;this.next.disabled=page===this.count-1
    if(this.frames)this.zoom.actual=this.frames[page].scale*72/96
    this.notify()
  }
  turn(index){
    if(!this.frames)return
    if(Number.isFinite(index))index=Math.min(this.count-1,Math.max(0,Math.trunc(index)));else index=this.page
    this.scroll.scrollTop=this.frames[index].top
    this.field.value=String(index+1);this.syncPage(index);this.schedule()
  }
  schedule(){if(!this.raf&&!this.disposed)this.raf=requestAnimationFrame(()=>{this.raf=0;this.visiblePages()})}
  visiblePages(){
    if(!this.frames||this.disposed||this.visible===false||this.restoring||!this.worker||this.tab.slot.hidden||!this.scroll.clientHeight)return
    const start=this.scroll.scrollTop-16,end=start+this.scroll.clientHeight
    const page=this.scroll.scrollTop>0 && this.scroll.scrollTop+this.scroll.clientHeight>=this.scroll.scrollHeight-1?this.count-1:this.pageAt(start+Math.min(40,this.scroll.clientHeight*.15))
    if(page!==this.page)this.syncPage(page)
    const first=this.pageAt(start),last=this.pageAt(end)
    const keepFirst=Math.max(0,first-1),keepLast=Math.min(this.count-1,last+1)
    for(const [i,item] of this.rendered)if(i<keepFirst||i>keepLast){item.paper.remove();item.canvas.width=item.canvas.height=0;this.rendered.delete(i)}
    const order=[page,...Array.from({length:last-first+1},(_,n)=>first+n).filter(i=>i!==page)]
    if(last+1<=keepLast)order.push(last+1)
    if(first-1>=keepFirst)order.push(first-1)
    this.pending=new Set()
    for(const i of order){
      let item=this.rendered.get(i)
      if(!item){
        const paper=element('div','pdf-surface'),canvas=element('canvas','pdf-page'),layer=element('div','pdf-matches')
        paper.dataset.page=i+1;canvas.width=canvas.height=0;canvas.hidden=true;canvas.setAttribute('role','img');canvas.setAttribute('aria-label',`PDF 第 ${i+1} 页`)
        layer.setAttribute('aria-hidden','true');paper.append(canvas,layer);this.stack.append(paper)
        item={paper,canvas,layer,version:-1};this.place(item,this.frames[i]);this.rendered.set(i,item)
      }
      if(item.version!==this.layoutVersion)this.pending.add(i)
    }
    this.paintFind();void this.paint()
  }
  async paint(){
    if(this.painting||!this.pending.size)return
    const i=this.pending.values().next().value, item=this.rendered.get(i),version=this.layoutVersion
    this.pending.delete(i);this.painting=true
    try{
      const page=await this.worker.call('render',[{page:i,scale:this.frames[i].scale,pixelRatio:window.devicePixelRatio||1}])
      if(this.disposed||this.rendered.get(i)!==item||this.layoutVersion!==version)return
      const c=item.canvas;c.width=page.width;c.height=page.height
      const pixels=new Uint8ClampedArray(page.pixels.buffer,page.pixels.byteOffset,page.pixels.byteLength)
      c.getContext('2d',{alpha:false}).putImageData(new ImageData(pixels,c.width,c.height),0,0)
      c.hidden=false;item.version=version;item.paper.querySelector('.pdf-notice')?.remove()
    }catch(e){if(!this.disposed&&this.rendered.get(i)===item){item.version=version;item.paper.append(element('p','pdf-notice',e.message))}}
    finally{this.painting=false;this.schedule()}
  }
  createPrintFrame(cfg) {
    // Print a separate document containing only full PDF pages. Its layout is
    // independent of the app window, split panes, scroll position and zoom.
    const frame = element('iframe', 'pdf-print-frame')
    frame.tabIndex = -1
    frame.setAttribute('aria-hidden','true')
    document.body.append(frame)
    const doc = frame.contentDocument
    doc.title = this.tab.name
    const style=doc.createElement('style')
    const rules=new Map()
    for(const {pw,ph} of cfg.sides){
      const key=`${pw}x${ph}`
      if(!rules.has(key)){
        const name=`pdf${rules.size}`
        rules.set(key,`@page ${name} {size:${pw}pt ${ph}pt;margin:0} section[data-size="${key}"] {page:${name};width:${pw}pt;height:${ph}pt}`)
      }
    }
    style.textContent=`@page{margin:0} html,body{margin:0;padding:0} section{position:relative;overflow:hidden;break-inside:avoid} section+section{break-before:page}`+[...rules.values()].join('\n')
    doc.head.append(style)
    return frame
  }
  async printTo(root,urls,cfg) {
    if(this.restoring)await this.reopening
    for (const side of cfg.sides) {
      const sheet=element('section');sheet.dataset.size=`${side.pw}x${side.ph}`
      for (const cell of side.cells) {
        const canvas=await pageCanvas(this.worker,cell.page,cell.width/this.sizes[cell.page][0]*2,cfg.color)
        const blob=await canvasBlob(canvas);canvas.width=canvas.height=0
        const img=element('img');img.src=URL.createObjectURL(blob);urls.push(img.src)
        appendPrintCell(sheet,side,cell,img)
      }
      updateSideWatermarks(sheet,side,cfg.watermark)
      root.append(sheet)
    }
  }
  async findMatches(query,valid){
    if (this.restoring) await this.reopening
    if (!this.worker || this.disposed) return []
    const groups=[]
    for(let page=0;page<this.count;page++){
      if(!valid())return []
      const boxes=await this.worker.call('find',[page,query]);if(boxes.length)groups.push({page,boxes,offsets:boxes.map((_,i)=>i)})
    }
    return grouped(groups)
  }
  clearFind(){this.match=null;for(const item of this.rendered.values()){item.layer.replaceChildren();item.match=null}}
  showMatch(query,results,index,reveal){
    const hit=results.at(index);this.match={results,hit}
    if(reveal&&this.frames){
      const f=this.frames[hit.group.page],r=hit.group.boxes[hit.index][0]
      if(r){this.scroll.scrollTo(Math.max(0,16+f.left+r[0]*f.width-this.scroll.clientWidth*.3),Math.max(f.top,16+f.top+r[1]*f.height-this.scroll.clientHeight*.3))}
      else this.turn(hit.group.page)
      this.schedule()
    }
    this.paintFind()
  }
  paintFind(){
    if(!this.match)return
    const {results,hit}=this.match
    for(const [page,item] of this.rendered){
      if(item.match===this.match)continue
      item.match=this.match;item.layer.replaceChildren()
      const group=results.groups.find(g=>g.page===page)
      group?.boxes.forEach((boxes,i)=>{for(const [x,y,w,h] of boxes){
        const box=element('span',group===hit.group&&i===hit.index?'find-hit current':'find-hit')
        Object.assign(box.style,{left:`${x*100}%`,top:`${y*100}%`,width:`${w*100}%`,height:`${h*100}%`});item.layer.append(box)
      }})
    }
  }
  get location(){return this.count?`第 ${this.page+1} / ${this.count} 页`:''}
  flush(){}
  activate(){this.layout()}
  destroy(){
    clearTimeout(this.bitmapTimer)
    clearTimeout(this.releaseTimer)
    clearTimeout(this.zoomTimer)
    this.disposed=true;cancelAnimationFrame(this.raf);this.resize.disconnect();this.worker?.close()
    for(const {canvas} of this.rendered.values())canvas.width=canvas.height=0
    this.rendered.clear();this.pending.clear()
  }
}
