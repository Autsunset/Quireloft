export function offsets(text, query) {
  const result=[]
  if (query) for(let at=text.indexOf(query);at!==-1;at=text.indexOf(query,at+query.length)) result.push(at)
  return result
}

export function lowerBound(array,value) {
  let lo=0,hi=array.length
  while(lo<hi){const mid=(lo+hi)>>>1;if(array[mid]<value)lo=mid+1;else hi=mid}
  return lo
}

// Flat navigation with compact per-page or per-cell match positions.
export function grouped(groups) {
  let length=0
  for(const group of groups){group.start=length;length+=group.offsets.length}
  return {groups,length,at(i){
    let lo=0,hi=groups.length
    while(lo<hi){const mid=(lo+hi)>>>1;if(groups[mid].start+groups[mid].offsets.length<=i)lo=mid+1;else hi=mid}
    const group=groups[lo]
    return group && {group,offset:group.offsets[i-group.start],index:i-group.start}
  }}
}
