export class PageZoom {
  constructor(scroll,fitPage,update) {
    this.select=document.createElement('select');this.select.className='page-zoom';this.select.setAttribute('aria-label','页面缩放')
    this.select.add(new Option('适合宽度','width'))
    if(fitPage)this.select.add(new Option('适合整页','page'))
    for(const percent of [50,75,100,125,150,200])this.select.add(new Option(`${percent}%`,String(percent/100)))
    this.select.value='1'
    this.select.onchange=()=>{update()}
    scroll.addEventListener('wheel',e=>{
      if(!e.ctrlKey||!e.deltaY)return
      e.preventDefault()
      const factor=e.deltaMode===1?16:e.deltaMode===2?scroll.clientHeight:1
      const previous=this.actual ?? (Number(this.select.value)||1)
      const next=Math.min(8,Math.max(.1,previous*Math.exp(-e.deltaY*factor*.0018)))
      this.set(next)
      const rect=scroll.getBoundingClientRect(), x=e.clientX-rect.left,y=e.clientY-rect.top
      const position={x,y,left:(scroll.scrollLeft+x)*next/previous-x,top:(scroll.scrollTop+y)*next/previous-y}
      this.actual=next
      update(position)
    },{passive:false})
  }
  set(scale) {
    const value=String(scale)
    if(![...this.select.options].some(o=>o.value===value)){
      this.custom??=new Option()
      this.custom.value=value;this.custom.textContent=`${Number((scale*100).toFixed(1))}%`
      if(!this.custom.parentNode)this.select.add(this.custom)
    }
    this.select.value=value
  }
}
