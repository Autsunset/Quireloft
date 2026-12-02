import { button, element, svgIcon } from './dom.js'
export { grouped, offsets } from './matches.js'

export function textRange(node,from,to) {
  const tree=document.createTreeWalker(node,NodeFilter.SHOW_TEXT),range=new Range()
  let text, pos=0, started=false
  while ((text=tree.nextNode())) {
    const end=pos+text.length
    if (!started && from<end) {range.setStart(text,Math.max(0,from-pos));started=true}
    if (started && to<=end){range.setEnd(text,to-pos);return range}
    pos=end
  }
}
export function scrollToRange(range,scroller) {
  const r=range.getBoundingClientRect(), bounds=scroller.getBoundingClientRect()
  if (r.top<bounds.top || r.bottom>bounds.bottom) scroller.scrollTop+=r.top-bounds.top-scroller.clientHeight*.35
  if (r.left<bounds.left||r.right>bounds.right) scroller.scrollLeft+=r.left-bounds.left-scroller.clientWidth*.2
}

export class FindBar {
  serial=0
  index=-1
  results=[]
  ranges=[]
  constructor(pane,slot) {
    this.pane=pane
    this.dom=element('div','find-bar')
    this.dom.setAttribute('role','search')
    this.dom.hidden=true
    this.input=element('input')
    this.input.type='search';this.input.placeholder='查找文字';this.input.setAttribute('aria-label','查找文字')
    this.counter=element('span','find-count')
    this.counter.setAttribute('role','status')
    this.prev=button('',()=>this.step(-1),'上一个匹配（Shift+Enter）')
    this.prev.append(svgIcon('m18 15-6-6-6 6', 14))
    this.next=button('',()=>this.step(1),'下一个匹配（Enter）')
    this.next.append(svgIcon('m6 9 6 6 6-6', 14))
    const close=button('',()=>this.close(),'关闭查找（Esc）')
    close.append(svgIcon('M6 6l12 12M18 6 6 18', 13))
    for(const [b,label] of [[this.prev,'上一个匹配'],[this.next,'下一个匹配'],[close,'关闭查找']])b.setAttribute('aria-label',label)
    this.dom.append(this.input,this.counter,this.prev,this.next,close)
    this.dom.addEventListener('keydown',e=>{
      if(e.isComposing || e.keyCode===229)return
      if(e.key==='Enter'&&e.target===this.input){e.preventDefault();this.step(e.shiftKey?-1:1)}
      if(e.key==='Escape'){e.preventDefault();this.close()}
    })
    this.input.oninput=e=>{if(!e.isComposing)this.queue()}
    this.input.oncompositionend=()=>this.queue()
    slot.prepend(this.dom)
    this.update()
  }
  open(){
    if(this.dom.hidden){this.previous=document.activeElement;this.dom.hidden=false}
    this.input.focus();this.input.select()
    if(this.input.value && !this.results.length)this.queue()
  }
  update(){
    this.prev.disabled=this.next.disabled=!this.results.length
    this.counter.textContent=this.busy?'查找中…':!this.input.value?'':this.results.length?`${this.index+1} / ${this.results.length}`:'无匹配'
  }
  queue(){
    const token=++this.serial
    clearTimeout(this.timer)
    this.results=[];this.index=-1;this.busy=!!this.input.value;this.highlights([])
    this.pane.clearFind?.()
    this.update()
    if(this.busy)this.timer=setTimeout(()=>{this.timer=null;this.run(token)},110)
  }
  async run(token){
    const query=this.input.value
    try {
      const results=await this.pane.findMatches(query,()=>token===this.serial)
      if(token!==this.serial)return
      this.results=results;this.index=results.length?Math.max(0,Math.min(this.resumeIndex??0,results.length-1)):-1;this.resumeIndex=null;this.busy=false;this.update()
      if(results.length)await this.show(true)
    } catch(e){if(token===this.serial){this.results=[];this.busy=false;this.update();this.counter.textContent=`查找失败 · ${e.message??e}`}}
  }
  async step(delta) {
    if(this.busy){if(this.timer){clearTimeout(this.timer);this.timer=null;await this.run(++this.serial)}return}
    if(!this.results.length)return
    this.index=(this.index+delta+this.results.length)%this.results.length;this.update();await this.show(true)
  }
  async show(reveal=false){
    if(this.dom.hidden||this.index<0)return
    try{await this.pane.showMatch(this.input.value,this.results,this.index,reveal)}
    catch(e){if(!this.dom.hidden)this.counter.textContent=`查找失败 · ${e.message??e}`}
  }
  highlights(ranges) {
    this.overlay?.remove()
    if(this.overlayScroll){this.overlayScroll.removeEventListener('scroll',this.repaint);this.overlayScroll=null}
    for(const [set,range] of this.ranges)set.delete(range)
    this.ranges=[]
    if(!globalThis.CSS?.highlights || !globalThis.Highlight){
      const first=ranges.find(([r])=>r)?.[0]
      if(!first)return
      const scroller=first.startContainer.parentElement.closest('.word-scroll,.prose,.grid-scroll')
      if(!scroller)return
      this.overlay??=element('div','find-overlay');document.body.append(this.overlay)
      this.repaint=()=>{
        this.overlay.replaceChildren()
        if(this.dom.hidden||!this.dom.offsetWidth)return
        const clip=scroller.getBoundingClientRect()
        for(const [range,current] of ranges)for(const r of range?.getClientRects()??[]){
          const left=Math.max(r.left,clip.left),top=Math.max(r.top,clip.top)
          const w=Math.min(clip.right,r.right)-left,h=Math.min(clip.bottom,r.bottom)-top
          if(w<=0||h<=0)continue
          const mark=element('i',current?'find-hit current':'find-hit')
          Object.assign(mark.style,{left:`${left}px`,top:`${top}px`,width:`${w}px`,height:`${h}px`})
          this.overlay.append(mark)
        }
      }
      this.overlayScroll=scroller;scroller.addEventListener('scroll',this.repaint,{passive:true});this.repaint();return
    }
    for(const [range,current] of ranges){
      if(!range)continue
      const name=current?'quireloft-current':'quireloft-match'
      let h=CSS.highlights.get(name)
      if(!h){h=new Highlight();h.priority=current?1:0;CSS.highlights.set(name,h)}
      h.add(range);this.ranges.push([h,range])
    }
  }
  releaseResults(){
    this.resumeIndex=this.index
    ++this.serial; clearTimeout(this.timer); this.results=[]; this.index=-1; this.busy=false
    this.highlights([]); this.pane.clearFind?.(); this.update()
  }
  invalidate(){if(!this.dom.hidden && this.input.value)this.queue()}
  close(restore=true){
    ++this.serial;clearTimeout(this.timer);this.highlights([]);this.dom.hidden=true
    this.results=[];this.index=-1;this.busy=false;this.pane.clearFind?.()
    if(restore && this.previous?.isConnected)this.previous.focus({preventScroll:true})
  }
}
