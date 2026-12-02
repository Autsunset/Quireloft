import { button, element } from './preview.js'

export function sameValue(a,b) {
  return a === b || (a != null && b != null && typeof a === 'object' && typeof b === 'object'
    && Object.keys(a).length === Object.keys(b).length && Object.keys(a).every(k => Object.hasOwn(b,k) && sameValue(a[k],b[k])))
}

export function setEntry(map,key,value) {
  const next = { ...map }
  if (value === undefined) delete next[key]
  else next[key] = value
  return next
}

function addSegment(parts,from,to,style) {
  if (from >= to || !Object.keys(style).length) return
  const last=parts.at(-1)
  if (last?.to === from && sameValue(last.style,style)) last.to=to
  else parts.push({from,to,style})
}
export function formatRange(ranges,from,to,key,value,base) {
  if (from===to) {
    const style={...ranges[0]?.style,[key]:value}
    if(value===(base[key]??(typeof value==='boolean'?false:undefined)))delete style[key]
    return Object.keys(style).length?[{from,to,style}]:[]
  }
  const edges=[...new Set([from,to,...ranges.flatMap(r=>[r.from,r.to])])].sort((a,b)=>a-b)
  const parts=[]
  for (let i=0;i+1<edges.length;i++) {
    const a=edges[i], b=edges[i+1]
    let style=ranges.find(r=>r.from<=a && r.to>=b)?.style ?? {}
    if (a>=from && b<=to) {
      style={...style,[key]:value}
      if (value===(base[key] ?? (typeof value==='boolean' ? false : undefined))) delete style[key]
    }
    addSegment(parts,a,b,style)
  }
  return parts
}

export function editRanges(ranges, old, text) {
  if (!ranges.length || old===text) return ranges
  let start=0, end=old.length, nextEnd=text.length
  while(start<end && start<nextEnd && old[start]===text[start]) start++
  if(start>0 && old.charCodeAt(start-1)>=0xd800 && old.charCodeAt(start-1)<=0xdbff)start--
  while(end>start && nextEnd>start && old[end-1]===text[nextEnd-1]) {end--;nextEnd--}
  if(end<old.length && old.charCodeAt(end)>=0xdc00 && old.charCodeAt(end)<=0xdfff){end++;nextEnd++}
  const delta=text.length-old.length, parts=[]
  const inherited=ranges.find(r=>r.from<=start && start<r.to) ?? ranges.find(r=>r.to===start)
  for (const r of ranges) addSegment(parts,r.from,Math.min(r.to,start),r.style)
  if (inherited) addSegment(parts,start,nextEnd,inherited.style)
  for (const r of ranges) addSegment(parts,Math.max(end,r.from)+delta,r.to+delta,r.style)
  if (!text && inherited) parts.push({from:0,to:0,style:inherited.style})
  return parts
}

export class FormatTools {
  constructor(sheet, apply, capture) {
    this.dom=element('div','format-tools')
    this.dom.setAttribute('role','toolbar')
    this.dom.setAttribute('aria-label',sheet?'单元格格式':'文字与段落格式')
    this.controls=new Map()
    this.dom.addEventListener('pointerdown',e=>{
      capture?.()
      if (e.target.closest('button')) e.preventDefault()
    })
    const control=(key,node,label)=>{
      node.setAttribute('aria-label',label);node.title=label;node.dataset.format=key
      this.controls.set(key,node);this.dom.append(node);return node
    }
    const select=(key,label,choices,numeric=false)=>{
      const s=control(key,element('select'),label)
      for (const [value,name] of choices) s.add(new Option(name,value))
      s.onchange=()=>apply(key,numeric?Number(s.value):s.value)
    }
    select('font','字体',['宋体','微软雅黑','等线','黑体','楷体','仿宋','SimSun','Microsoft YaHei','Calibri','Arial','Times New Roman'].map(n=>[n,n]))
    const size=control('size',element('input','font-size'),'字号（磅）')
    size.type='number'; size.min=1;size.max=400;size.step=.5
    size.onchange=()=>{if(size.value && size.validity.valid)apply('size',size.valueAsNumber)}
    size.onkeydown=e=>{if(e.key==='Enter'){e.preventDefault();size.blur()}}
    for (const [key,text,name] of [['bold','B','加粗'],['italic','I','斜体'],['underline','U','下划线']]) {
      const b=control(key,button(text,()=>apply(key,b.getAttribute('aria-pressed')!=='true')),name)
    }
    for(const [key,label] of sheet?[['color','文字颜色'],['fill','填充颜色']]:[['color','文字颜色']]){
      const wrap=element('label','color-control',key==='fill'?'填充':'字色')
      const input=control(key,element('input'),label);input.type='color';input.onchange=()=>apply(key,input.value.slice(1).toUpperCase())
      wrap.append(input);this.dom.append(wrap)
    }
    const align=[['left','左对齐'],['center','居中'],['right','右对齐']]
    if (sheet)align.unshift(['general','自动对齐']);else align.push(['both','两端对齐'])
    select('align',sheet?'单元格对齐':'段落对齐',align)
    if (sheet)select('number','数字格式',[[0,'常规'],[2,'两位小数'],[9,'百分比'],[10,'百分比（两位）'],[14,'日期']],true)
  }
  sync(style,enabled=true) {
    for (const [key,c] of this.controls) {
      c.disabled=!enabled
      const v=style[key]
      if (c.tagName==='BUTTON') c.setAttribute('aria-pressed',String(!!v))
      else if(c.type==='color') c.value=v ? `#${String(v).replace('#','')}` : key==='fill'?'#ffffff':'#000000'
      else if (c!==document.activeElement || c.tagName==='SELECT') {
        const text=String(v ?? ({font:'默认字体',size:11,align:this.controls.has('number')?'general':'left',number:0})[key])
        if (c.tagName==='SELECT' && ![...c.options].some(o=>o.value===text)) {
          const option=new Option(key==='number'?'自定义':text,text);option.disabled=key==='number'||text==='默认字体';c.add(option)
        }
        c.value=text
      }
    }
  }
}
