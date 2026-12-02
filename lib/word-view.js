import { button, element } from './dom.js'
import { FormatTools, formatRange, sameValue, setEntry } from './format-tools.js'
import { grouped, offsets, textRange, scrollToRange } from './find-bar.js'
import { PageZoom } from './page-zoom.js'

const nextTask = () => new Promise(resolve => setTimeout(resolve, 0))
const clamp = (value, min, max) => Math.min(max, Math.max(min, value))
function styleText(node, style) {
  if (!style) return
  const css = node.style
  if (style.bold !== undefined) css.fontWeight = style.bold ? 'bold' : 'normal'
  if (style.italic !== undefined) css.fontStyle = style.italic ? 'italic' : 'normal'
  if (style.underline !== undefined || style.strike !== undefined) css.textDecoration = [style.underline && 'underline', style.strike && 'line-through'].filter(Boolean).join(' ') || 'none'
  if (style.font) css.fontFamily = `${JSON.stringify(style.font)}, SimSun, serif`
  if (style.size) css.fontSize = `${clamp(style.size, 1, 400)}pt`
  if (style.color) css.color = `#${style.color}`
  if (style.align) css.textAlign = ({ both: 'justify', center: 'center', right: 'right', left: 'left', end: 'right' })[style.align] ?? 'start'
  for (const [name, prop] of [['before','marginTop'],['after','marginBottom'],['left','marginLeft'],['indent','textIndent']]) {
    if (style[name] !== undefined) css[prop] = `${clamp(style[name], -100, 300)}pt`
  }
  if (style.line) css.lineHeight = clamp(style.line, .6, 8)
}
function rasterType(b) {
  if (b[0] === 0x89 && b[1] === 0x50 && b[2] === 0x4e) return 'image/png'
  if (b[0] === 0xff && b[1] === 0xd8) return 'image/jpeg'
  if (b[0] === 0x47 && b[1] === 0x49 && b[2] === 0x46) return 'image/gif'
  if (b[0] === 0x42 && b[1] === 0x4d) return 'image/bmp'
  if (b[0] === 0x52 && b[1] === 0x49 && b[8] === 0x57 && b[9] === 0x45) return 'image/webp'
}

export class WordView {
  blocks = []
  pages = [[]]
  page = 0
  version = 0
  images = new Map()
  urls = []
  constructor(pane) {
    this.pane = pane
    this.paper = pane.info.paper
    this.dom = element('section', 'office-pane')
    this.nav = element('div', 'word-nav')
    this.prev = button('上一页', () => this.turn(this.page - 1))
    this.next = button('下一页', () => this.turn(this.page + 1))
    this.field = element('input', 'page-field')
    this.field.type = 'number'; this.field.min = '1'; this.field.setAttribute('aria-label', '跳到 Word 页')
    this.field.onchange = () => this.turn(Number(this.field.value) - 1)
    this.count = element('span')
    this.scroll=element('div','word-scroll')
    this.scroll.addEventListener('pointerdown',e=>this.selectAcrossRuns(e))
    this.zoom=new PageZoom(this.scroll,false,position=>{
      this.resize()
      if(position)this.scroll.scrollTo(position.left,position.top)
    })
    this.nav.append(this.prev,this.field,this.count,this.next,this.zoom.select)
    this.scroll.addEventListener('focusout', event => {
      const node=event.target.closest('.word-run[contenteditable]')
      const selection=document.getSelection()
      if (node && selection?.rangeCount && node.contains(selection.anchorNode)) {
        const position=(target,offset)=>{
          const r=new Range();r.selectNodeContents(node);r.setEnd(target,offset);return r.toString().length+Number(node.dataset.from)
        }
        this.caret={id:node.dataset.id,anchor:position(selection.anchorNode,selection.anchorOffset),head:position(selection.focusNode,selection.focusOffset)}
      }
      if (this.needsLayout) {
        clearTimeout(this.timer)
        this.timer=setTimeout(() => { if (!this.scroll.contains(document.activeElement)) this.refresh() },125)
      }
    })
    this.tools=new FormatTools(false,(key,value)=>this.format(key,value),()=>this.rememberSelection())
    this.tools.dom.hidden=pane.mode!=='edit'
    this.tools.sync({},false)
    this.onSelection=()=>{
      if (this.pane.tab.slot.hidden || this.pane.mode!=='edit' || this.selectionFrame) return
      this.selectionFrame=requestAnimationFrame(()=>{
        this.selectionFrame=0
        if (this.pane.disposed || this.pane.tab.slot.hidden || this.pane.mode!=='edit') return
        const n=document.getSelection()?.anchorNode
        if(n && this.scroll.contains(n) && !this.tools.dom.contains(document.activeElement))this.rememberSelection()
      })
    }
    document.addEventListener('selectionchange',this.onSelection)
    this.dom.append(this.nav,this.tools.dom,this.scroll)
    this.resizer=new ResizeObserver(()=>this.resize())
    this.resizer.observe(this.scroll)
  }
  get location() { return `第 ${this.page+1} / ${this.pages.length} 页` }
  text(span) {
    const full=this.pane.data(span.id,null) ?? span.text
    return span.from === undefined ? full : full.slice(span.from,span.to)
  }
  imageUrl(id) {
    if (!this.images.has(id)) {
      this.images.set(id,this.pane.worker.call('image',[id]).then(bytes => {
        const type=rasterType(bytes)
        if (!type || this.pane.disposed) return null
        const url=URL.createObjectURL(new Blob([bytes],{type})); this.urls.push(url); return url
      }).catch(()=>null))
    }
    return this.images.get(id)
  }
  span(span, measure, block) {
    if (span.type==='break') return element('br')
    if (span.type==='tab') return document.createTextNode('\t')
    if (span.type==='page') return element('br')
    if (span.type==='image') {
      const box=element('span','word-image')
      box.style.display='inline-block'; box.style.maxWidth='100%'; box.style.verticalAlign='middle'
      const w=clamp(span.width ?? 160,1,3000), h=clamp(span.height ?? 100,1,4000)
      const scale=Math.min(1,this.printWidth/w,this.printHeight/h)
      box.style.width=`${w*scale}px`; box.style.height=`${h*scale}px`
      if (!measure) {
        box.textContent=span.alt
        if (span.id) this.imageUrl(span.id).then(url=>{
          if (!url || !box.isConnected) return
          const img=element('img'); img.alt=span.alt; img.style.width='100%'; img.style.height='100%'; img.src=url; box.replaceChildren(img)
        })
      }
      return box
    }
    const value=this.text(span), start=span.from??0
    const s=element('span','word-run')
    const base={...block.style,...span.style}
    styleText(s,base)
    const segments=this.pane.edits.wordFormats[span.id]??[]
    let pos=0
    for (const piece of segments) {
      const from=Math.max(0,piece.from-start),to=Math.min(value.length,piece.to-start)
      if (from>to||to<pos) continue
      if(from>pos)s.append(document.createTextNode(value.slice(pos,from)))
      const formatted=element('span','',value.slice(from,to))
      styleText(formatted,{...base,...piece.style});s.append(formatted);pos=to
    }
    if(pos<value.length || !segments.length)s.append(document.createTextNode(value.slice(pos)))
    if (!measure) {
      s.dataset.id=span.id;s.dataset.from=start
      s.wordSpan=span;s.paragraph=block
    }
    if (!measure && this.pane.mode==='edit') {
      s.contentEditable='plaintext-only'
      s.setAttribute('role','textbox')
      s.setAttribute('aria-label','Word 正文')
      s.spellcheck=false
      let old=this.text(span)
      s.oninput=()=>{
        const value=s.innerText.replace(/\r\n?/g,'\n')
        const full=this.pane.data(span.id,null) ?? span.text
        const from=span.from ?? 0
        const text=full.slice(0,from)+value+full.slice(from+old.length)
        if (this.pane.change(span.id,null,text,span.text)) {
          if (span.from !== undefined) {
            const delta=value.length-old.length
            for (const part of this.fragments.get(span.id) ?? []) {
              if (part===span) part.to+=delta
              else if (part.from>from) { part.from+=delta; part.to+=delta }
            }
          }
          this.needsLayout=true
        }
        old=value
      }
    }
    return s
  }
  block(block, measure) {
    if (block.type==='p') {
      const p=element('p'); styleText(p,{...block.style,align:this.pane.edits.paragraphs[block.pid]??block.style.align})
      if (block.style?.marker) p.append(element('span','word-list-label',block.style.marker+' '))
      for (const span of block.spans) p.append(this.span(span,measure,block))
      return p
    }
    const table=element('table')
    for (const cells of block.rows) {
      const row=element('tr')
      for (const cell of cells) {
        const td=element('td'); td.colSpan=clamp(cell.span||1,1,64)
        td.rowSpan=clamp(cell.rowSpan||1,1,65534)
        if (cell.fill) td.style.backgroundColor=`#${cell.fill}`
        if (cell.width) td.style.width=`${cell.width}pt`
        for (const b of cell.blocks) td.append(this.block(b,measure))
        row.append(td)
      }
      table.append(row)
    }
    return table
  }
  units(fromBlock = 0) {
    const result=[]
    for (let idx = fromBlock; idx < this.blocks.length; idx++) {
      const block = this.blocks[idx]
      if (block.type==='table') {
        let rows=[],last=0
        block.rows.forEach((row,index)=>{
          rows.push(row)
          for (const cell of row) last=Math.max(last,index+(cell.rowSpan||1)-1)
          if (index>=last || index===block.rows.length-1) { result.push({type:'table',rows,table:block}); rows=[] }
        })
      } else {
        if (block.style.pageBefore) result.push(null)
        let spans=[]
        for (const s of block.spans) {
          if (s.type==='page') { if (spans.length) result.push({...block,spans}); result.push(null); spans=[] }
          else spans.push(s)
        }
        if (spans.length) result.push({...block,spans})
        if (block.nextPage) result.push(null)
      }
    }
    return result
  }
  async load() {
    let paginated = 0
    for (let i=0; i<this.pane.info.count; i+=160) {
      this.blocks.push(...await this.pane.worker.call('blocks',[i,160]))
      if (this.pane.disposed) return
      if (!i && this.pane.info.count>160) {
        await this.paginate(0)
        paginated = this.blocks.length
      }
    }
    if (this.blocks.length > paginated || !paginated) await this.paginate(paginated)
  }
  async paginate(fromBlock = 0) {
    const version=++this.version
    this.needsLayout=false
    const p=this.paper
    this.printWidth=Math.max(72,(p.width-p.left-p.right)*96/72)
    this.printHeight=Math.max(100,(p.height-p.top-p.bottom)*96/72)
    const measure=element('div','word-paper')
    Object.assign(measure.style,{position:'fixed',left:'-20000px',top:'0',visibility:'hidden',width:`${this.printWidth}px`,margin:'0',display:'flow-root'})
    document.body.append(measure)
    const append = fromBlock > 0 && this.pages.length > 0 && this.fragments instanceof Map
    const pages = append ? this.pages : [[]]
    const fragments = append ? this.fragments : new Map()
    let used = append ? (this.lastPageUsed ?? 0) : 0
    const newPage=()=>{if (pages.at(-1).length) {pages.push([]); used=0}}
    const size=node=>{
      const css=getComputedStyle(node)
      return node.getBoundingClientRect().height+parseFloat(css.marginTop)+parseFloat(css.marginBottom)
    }
    const heightOf=b=>{const n=this.block(b,true); measure.replaceChildren(n); return size(n)}
    const push=(unit,h)=>{
      if (used+h>this.printHeight+.5 && used) newPage()
      pages.at(-1).push(unit); used+=h
    }
    const splitLong=block=>{
      let spans=[]
      const flush=()=>{if (spans.length) {const unit={...block,spans}; push(unit,heightOf(unit)); spans=[]}}
      for (const s of block.spans) {
        if (s.text===undefined) {
          if (spans.length && heightOf({...block,spans:[...spans,s]})>this.printHeight) flush()
          spans.push(s); continue
        }
        const value=this.text(s)
        let from=0
        do {
          const cut=to=>({...s,from,to})
          let lo=from,hi=value.length
          while (lo<hi) {
            const mid=Math.ceil((lo+hi)/2)
            if (heightOf({...block,spans:[...spans,cut(mid)]})<=this.printHeight+.5) lo=mid
            else hi=mid-1
          }
          if (lo===from && spans.length) {flush();continue}
          if (lo===from && lo<value.length) lo++
          if (lo<value.length && value.charCodeAt(lo)>=0xdc00 && value.charCodeAt(lo)<=0xdfff && value.charCodeAt(lo-1)>=0xd800 && value.charCodeAt(lo-1)<=0xdbff) {
            lo = lo-from>1 ? lo-1 : lo+1
          }
          const part=cut(lo);spans.push(part)
          if (!fragments.has(s.id)) fragments.set(s.id,[])
          fragments.get(s.id).push(part)
          from=lo
          if (from<value.length) flush()
        } while (from<value.length)
      }
      flush()
    }
    try {
      const units=this.units(append ? fromBlock : 0)
      for (let i=0;i<units.length;i+=48) {
        if (version!==this.version || this.pane.disposed) return
        const batch=units.slice(i,i+48)
        const nodes=batch.map(b=>b?this.block(b,true):null)
        measure.replaceChildren(...nodes.filter(Boolean))
        const heights=nodes.map(n=>n?size(n):0)
        batch.forEach((b,j)=>{
          if (!b) newPage()
          else if (heights[j]>this.printHeight && b.type==='p') splitLong(b)
          else push(b,heights[j])
        })
        if (i+48<units.length) await nextTask()
      }
      if (!pages.at(-1).length && pages.length>1) { pages.pop(); used = this.printHeight }
      this.pages=pages; this.fragments=fragments; this.lastPageUsed=used
      this.turn(Math.min(this.page,pages.length-1),false)
    } finally {measure.remove()}
  }
  turn(index,reset=true) {
    if (!Number.isInteger(index)||index<0||index>=this.pages.length) {this.field.value=this.page+1;return}
    if(this.page!==index){this.targets=null;this.syncTools()}
    this.page=index
    const paper=this.makePaper(index)
    const y=this.scroll.scrollTop
    this.scroll.replaceChildren(paper); this.pageElement=paper
    this.resize(); this.scroll.scrollTop=reset?0:y
    this.field.value=index+1; this.field.max=this.pages.length; this.count.textContent=`/ ${this.pages.length} 页`
    this.prev.disabled=!index; this.next.disabled=index+1>=this.pages.length
    this.pane.notify()
    this.pane.findBar?.show()
  }
  makePaper(index) {
    const paper=element('div','word-paper'), p=this.paper
    paper.style.width=`${p.width}pt`; paper.style.minHeight=`${p.height}pt`
    paper.style.padding=`${p.top}pt ${p.right}pt ${p.bottom}pt ${p.left}pt`
    for (const kind of ['header','footer']) {
      const variants=this.pane.info.margins?.[kind] ?? {}
      const blocks=!index && p.first ? variants.first : (index%2 ? variants.even : null) ?? variants.default
      if (!blocks?.length) continue
      const area=element('div',`word-${kind}`)
      area.style.left=`${p.left}pt`;area.style.right=`${p.right}pt`
      area.style[kind==='header'?'top':'bottom']=`${p[kind]}pt`
      for (const b of blocks) area.append(this.block(b,false))
      paper.append(area)
    }
    let previous, lastTable
    for (const b of this.pages[index]) {
      if (b.table && previous===b.table) lastTable.append(...this.block(b,false).rows)
      else {
        const node=this.block(b,false); paper.append(node)
        if (b.table) lastTable=node
      }
      previous=b.table
    }
    return paper
  }
  async printTo(root) {
    if (this.needsLayout) await this.paginate()
    for (let i=0; i<this.pages.length; i++) root.append(this.makePaper(i))
    await Promise.all(this.images.values())
  }
  resize() {
    if (!this.pageElement || !this.scroll.clientWidth) return
    this.zoom.actual=this.zoom.select.value==='width'?Math.max(.01,(this.scroll.clientWidth-32)/(this.paper.width*96/72)):Number(this.zoom.select.value)
    this.pageElement.style.zoom=this.zoom.actual
  }
  selectAcrossRuns(event) {
    const first=event.target.closest('.word-run')
    if(!first||this.pane.mode!=='edit'||event.pointerType!=='mouse'||event.button!==0||event.shiftKey)return
    const point=(x,y)=>{
      const range=document.caretRangeFromPoint?.(x,y)
      if(range)return [range.startContainer,range.startOffset]
      const p=document.caretPositionFromPoint?.(x,y)
      return p&&[p.offsetNode,p.offset]
    }
    const anchor=point(event.clientX,event.clientY)
    if(!anchor || !first.contains(anchor[0]))return
    const move=e=>{
      if(e.pointerId!==event.pointerId||!(e.buttons&1))return
      const head=point(e.clientX,e.clientY)
      if(!head||!this.scroll.contains(head[0])||first.contains(head[0]))return
      e.preventDefault()
      document.getSelection().setBaseAndExtent(...anchor,...head)
      this.rememberSelection()
    }
    const stop=()=>{
      window.removeEventListener('pointermove',move,true)
      window.removeEventListener('pointerup',stop,true)
      window.removeEventListener('pointercancel',stop,true)
      this.stopSelection=null
    }
    this.stopSelection?.();this.stopSelection=stop
    window.addEventListener('pointermove',move,true)
    window.addEventListener('pointerup',stop,true)
    window.addEventListener('pointercancel',stop,true)
  }
  rememberSelection() {
    const h=this.selectionPaint
    if(h){h.set.delete(h.range);this.selectionPaint=null}
    const selection=document.getSelection()
    if (!selection?.rangeCount) return
    const range=selection.getRangeAt(0)
    if (!this.scroll.contains(range.startContainer)||!this.scroll.contains(range.endContainer)) return
    const targets=[]
    for (const node of this.scroll.querySelectorAll('.word-run')) {
      if (!range.intersectsNode(node)) continue
      const span=node.wordSpan, base=Number(node.dataset.from), length=node.textContent.length
      const offset=(point,n,fallback)=>{
        if (!node.contains(point)) return fallback
        const r=document.createRange();r.selectNodeContents(node);r.setEnd(point,n);return r.toString().length
      }
      const from=offset(range.startContainer,range.startOffset,0),to=offset(range.endContainer,range.endOffset,length)
      if (!range.collapsed && from===to) continue
      targets.push({span,block:node.paragraph,from:base+(range.collapsed?0:from),to:base+(range.collapsed?length:to)})
    }
    if(targets.length>1&&globalThis.CSS?.highlights&&globalThis.Highlight){
      let set=CSS.highlights.get('quireloft-format-selection')
      if(!set){set=new Highlight();CSS.highlights.set('quireloft-format-selection',set)}
      const painted=range.cloneRange();set.add(painted);this.selectionPaint={set,range:painted}
    }
    if (targets.length) {this.targets=targets;this.syncTools()}
  }
  syncTools() {
    const t=this.targets?.[0]
    const base=t?{...t.block.style,...t.span.style}:{}
    const style=t?this.pane.edits.wordFormats[t.span.id]?.find(r=>r.from<=t.from && (r.to>t.from||t.from===t.to))?.style:{}
    this.tools.sync({...base,...style,align:this.pane.edits.paragraphs[t?.block.pid]??base.align},!!t)
  }
  format(key,value) {
    if (!this.targets?.length || this.pane.mode!=='edit') return
    let {paragraphs,wordFormats}=this.pane.edits
    for (const {span,block,from,to} of this.targets) {
      if (key==='align') paragraphs=setEntry(paragraphs,block.pid,value===(block.style.align??'left')?undefined:value)
      else {
        const ranges=formatRange(wordFormats[span.id]??[],from,to,key,value,{...block.style,...span.style})
        wordFormats=setEntry(wordFormats,span.id,ranges.length?ranges:undefined)
      }
    }
    const next={...this.pane.edits,paragraphs,wordFormats}
    if (!sameValue(next,this.pane.edits)) {this.pane.applyChanges(next);this.syncTools();this.refresh()}
  }
  activate() {
    this.resize()
    if (this.pane.mode!=='edit' || !this.caret) return
    const {id,anchor,head}=this.caret
    const run=[...this.scroll.querySelectorAll(`.word-run[data-id="${id}"]`)].find(n=>{
      const from=Number(n.dataset.from)
      return head>=from && head<=from+n.textContent.length
    })
    if (!run) return
    const point=offset=>{
      let rest=Math.max(0,offset-Number(run.dataset.from)),tree=document.createTreeWalker(run,NodeFilter.SHOW_TEXT),text
      while ((text=tree.nextNode())) { if (rest<=text.length) return [text,rest]; rest-=text.length }
      return [run,run.childNodes.length]
    }
    run.focus({preventScroll:true})
    document.getSelection()?.setBaseAndExtent(...point(anchor),...point(head))
  }
  setMode() {
    this.tools.dom.hidden=this.pane.mode!=='edit'
    this.syncTools()
    if (this.needsLayout) this.refresh(); else this.turn(this.page,false)
  }
  refresh() { return this.paginate().catch(e=>this.pane.error(e)) }
  async findMatches(query,valid) {
    const groups=[]
    const visit=(blocks,page)=>{
      for(const block of blocks){
        if(block.type==='table'){for(const row of block.rows)for(const cell of row)visit(cell.blocks,page);continue}
        let text='',pieces=[]
        for(const span of block.spans){
          if(span.text===undefined){text+=span.type==='tab'?'\t':'\n';continue}
          const value=this.text(span)
          pieces.push({start:text.length,length:value.length,id:span.id,from:span.from??0})
          text+=value
        }
        const matches=offsets(text,query)
        if(matches.length)groups.push({page,pieces,offsets:matches})
      }
    }
    for(let i=0;i<this.pages.length;i++){
      if(!valid())return []
      const p=this.paper
      for(const kind of ['header','body','footer']){
        const parts=this.pane.info.margins?.[kind]??{}
        visit(kind==='body'?this.pages[i]:((!i && p.first?parts.first:(i%2?parts.even:null)??parts.default)??[]),i)
      }
      if(i%32===31)await nextTask()
    }
    return grouped(groups)
  }
  showMatch(query,results,index,reveal) {
    const current=results.at(index)
    if(reveal && current.group.page!==this.page)this.turn(current.group.page)
    const nodes=new Map([...this.scroll.querySelectorAll('.word-run')].map(n=>[`${n.dataset.id}:${n.dataset.from}`,n]))
    const ranges=[]
    let selected
    for(const group of results.groups){
      if(group.page!==this.page)continue
      for(const pos of group.offsets)for(const piece of group.pieces){
        const from=Math.max(pos,piece.start),to=Math.min(pos+query.length,piece.start+piece.length)
        const node=nodes.get(`${piece.id}:${piece.from}`)
        if(!node||from>=to)continue
        const range=textRange(node,from-piece.start,to-piece.start)
        const hit=current.group===group&&current.offset===pos
        ranges.push([range,hit]);if(hit&&range&&!selected)selected=range
      }
    }
    this.pane.findBar.highlights(ranges)
    if(reveal&&selected)scrollToRange(selected,this.scroll)
  }
  destroy() {
    this.stopSelection?.()
    cancelAnimationFrame(this.selectionFrame)
    if(this.selectionPaint)this.selectionPaint.set.delete(this.selectionPaint.range)
    this.version++; this.resizer.disconnect(); clearTimeout(this.timer)
    document.removeEventListener('selectionchange',this.onSelection)
    for (const url of this.urls) URL.revokeObjectURL(url)
  }
}
