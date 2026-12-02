import { Decoration, ViewPlugin } from '@codemirror/view'
import { StateEffect } from '@codemirror/state'
import { lowerBound } from './matches.js'

export const changeFind = StateEffect.define()
const ordinary=Decoration.mark({class:'ql-hit'}),active=Decoration.mark({class:'ql-hit ql-current'})
export const editorFind=ViewPlugin.fromClass(class {
  decorations=Decoration.none
  update(update){
    let rebuild=update.viewportChanged||update.docChanged
    for(const tr of update.transactions)for(const e of tr.effects){
      if(e.is(changeFind)){this.matches=e.value;rebuild=true}
    }
    if(update.docChanged)this.matches=null
    if(!rebuild)return
    const marks=[], spec=this.matches
    if(spec)for(const {from,to} of update.view.visibleRanges){
      for(let i=lowerBound(spec.offsets,Math.max(0,from-spec.length+1));i<spec.offsets.length && spec.offsets[i]<to;i++){
        const start=Math.max(from,spec.offsets[i]),end=Math.min(to,spec.offsets[i]+spec.length)
        if(end>start)marks.push((spec.offsets[i]===spec.current?active:ordinary).range(start,end))
      }
    }
    this.decorations=Decoration.set(marks,true)
  }
},{decorations:p=>p.decorations})
