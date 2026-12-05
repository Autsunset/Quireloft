import { mkdtemp, readFile, writeFile, rm, open } from 'node:fs/promises'
import { tmpdir, platform, cpus, totalmem } from 'node:os'
import { join, resolve } from 'node:path'
import assert from 'node:assert/strict'
import { zipSync, unzipSync, strToU8 } from 'fflate'
import { browserSession, wait } from './browser-session.mjs'
import { scrollWorkbook } from './sheet-selection.mjs'

const MiB=1024*1024
const root=await mkdtemp(join(process.env.QUIRELOFT_TEST_TMP || tmpdir(),'quireloft-perf-'))
const file=name=>join(root,name)
const results={os:platform(),cpu:cpus()[0].model,ramMiB:Math.round(totalmem()/MiB),scenarios:{}}
const round=n=>Math.round(n*10)/10
const percentile=(values,p)=>round([...values].sort((a,b)=>a-b)[Math.ceil(values.length*p)-1])
async function repeatLines(path,bytes,base,rows) {
  const handle=await open(path,'w')
  try {
    const width=Math.floor(bytes/rows), extra=bytes%rows
    for (const [length,count] of [[width+1,extra],[width,rows-extra]]) {
      if (!count) continue
      const line=base.padEnd(length-2,' ')+'\r\n'
      const batch=line.repeat(4096)
      for (let r=0;r<count;r+=4096) await handle.write(r+4096<=count?batch:line.repeat(count-r))
    }
  } finally {await handle.close()}
}
await repeatLines(file('启动.txt'),MiB,'FIRST text',16384)
await repeatLines(file('高亮.cpp'),10*MiB,'int value = 42; // C++',81920)
await repeatLines(file('百万行.log'),100*MiB,'2026-12-02 01:00:00 INFO entry',1_000_000)
await repeatLines(file('百万行.csv'),100*MiB,'00123,"garden,notes",field',1_000_000)
await writeFile(file('长行.json'),'{"data":"'+'x'.repeat(3*MiB)+'"}')
await writeFile(file('大工作表.xlsx'), await scrollWorkbook(20000))
const paper=unzipSync(await readFile(resolve('验收样本/图文笔记.docx')))
paper['word/document.xml']=strToU8('<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body>'+
  '<w:p><w:r><w:t>后台读写的文档包含中文段落和分页。</w:t></w:r></w:p>'.repeat(6000)+'<w:sectPr/></w:body></w:document>')
await writeFile(file('后台.docx'),zipSync(paper))

const app=await browserSession()
const {page}=app
const panel=page.locator('.pane:visible')
const system=await app.browser.newBrowserCDPSession()
const errors=[]
page.on('pageerror',e=>errors.push(e.message))
async function memory() {
  if (platform()!=='linux') return null
  const {processInfo}=await system.send('SystemInfo.getProcessInfo')
  const samples=await Promise.all(processInfo.map(async({id})=>{
    try {const s=await readFile(`/proc/${id}/smaps_rollup`,'utf8');return +s.match(/^Pss:\s+(\d+)/m)[1]} catch {return 0}
  }))
  return round(samples.reduce((a,b)=>a+b,0)/1024)
}
async function opened(path, selector) {
  await page.locator('#file').setInputFiles(path)
  await panel.locator(selector).first().waitFor()
  const elapsed=await page.evaluate(async()=>{
    await new Promise(requestAnimationFrame)
    await new Promise(requestAnimationFrame)
    return performance.now()-window.selectedAt
  })
  return round(elapsed)
}
async function closeFile(name) {
  page.once('dialog',d=>d.accept())
  await page.getByRole('button',{name:`关闭 ${name}`,exact:true}).click()
  await page.getByRole('tab',{name,exact:true}).waitFor({state:'detached'})
  page.removeAllListeners('dialog')
}
try {
  await page.addInitScript(()=>{
    document.addEventListener('change',e=>{if(e.target.id==='file')window.selectedAt=performance.now()},true)
    window.strokes=[]
    document.addEventListener('keydown',e=>{
      if (e.key!=='x' || !window.sampleKeys) return
      const start=performance.now()
      requestAnimationFrame(()=>requestAnimationFrame(()=>window.strokes.push(performance.now()-start)))
    },true)
  })
  const load=Date.now()
  await page.goto(app.url)
  await page.locator('#sample-note').click()
  await panel.locator('.prose h1').waitFor()
  results.browser=app.browser.version()
  results.firstWindowMs=Date.now()-load
  const times=[]
  for (let i=0;i<4;i++) {
    times.push(await opened(file('启动.txt'),'.cm-content[contenteditable=true]'))
    await closeFile('启动.txt')
  }
  results.scenarios.text1MiB={firstMs:times[0],warmMs:times.slice(1)}
  const codeOpen=await opened(file('高亮.cpp'),'.cm-content[contenteditable=true]')
  await panel.locator('.cm-line span').first().waitFor()
  const code=panel.locator('.cm-content')
  await code.focus()
  await page.evaluate(()=>window.sampleKeys=true)
  for (let i=0;i<65;i++) {await page.keyboard.press('x');await page.waitForFunction(n=>window.strokes.length>=n,i+1)}
  const strokes=await page.evaluate(()=>{window.sampleKeys=false;return window.strokes})
  assert.ok((await code.innerText()).includes('x'.repeat(65)))
  results.scenarios.code10MiB={openMs:codeOpen,highlighted:true,keys:strokes.length,p50Ms:percentile(strokes,.5),p95Ms:percentile(strokes,.95),maxMs:round(Math.max(...strokes))}
  await closeFile('高亮.cpp')
  for (const [name,key] of [['百万行.log','log100MiB'],['百万行.csv','csv100MiB'],['长行.json','singleLineJSON']]) {
    const firstMs=await opened(file(name),'.cm-content')
    if (name!=='长行.json') {
      assert.ok(await panel.locator('.cm-scroller').evaluate(n=>{n.scrollTop=120;return n.scrollTop>0}))
    }
    await page.waitForFunction(()=>!document.getElementById('save').disabled)
    const indexMs=round(await page.evaluate(()=>performance.now()-window.selectedAt))
    const num=panel.getByRole('spinbutton',{name:'跳到分块'})
    const pages=Number(await num.getAttribute('max'))
    await num.fill(String(pages));await num.press('Enter')
    await page.waitForFunction(p=>+document.querySelector('.pane:not([hidden]) .page-slider').value===p-1,pages)
    results.scenarios[key]={firstPaintMs:firstMs,indexMs,pages}
    await closeFile(name)
  }
  const sheetFirstMs = await opened(file('大工作表.xlsx'), '.office-grid td[data-row]')
  const scroll = panel.locator('.office-scroll')
  const sheetSamples = []
  let maxRowsRendered = 0, lastRow = 0
  for (const row of Array.from({ length: 20 }, (_, i) => 200 + i * 910)) {
    await scroll.evaluate((node, row) => {
      window.sheetScrollStart = performance.now()
      node.scrollTop = row * 28
    }, row)
    const visible = await page.waitForFunction(previous => {
      const node = document.querySelector('.pane:not([hidden]) .office-scroll')
      const { right, bottom } = node.querySelector('thead th').getBoundingClientRect()
      const cell = document.elementFromPoint(right + 12, bottom + 15)?.closest('td[data-col="1"]')
      const r = +cell?.dataset.row
      return r > previous + 100 && cell.textContent === `记录 ${r}` ? r : false
    }, lastRow)
    lastRow = await visible.jsonValue()
    sheetSamples.push(await page.evaluate(() => performance.now() - window.sheetScrollStart))
    maxRowsRendered = Math.max(maxRowsRendered, await panel.locator('.office-grid tr[aria-rowindex]').count())
  }
  assert.ok(maxRowsRendered <= 96)
  results.scenarios.sheetScroll = {
    rows: 20000, firstPaintMs: sheetFirstMs, scrollSteps: sheetSamples.length,
    p50Ms: percentile(sheetSamples, .5), p95Ms: percentile(sheetSamples, .95), maxRowsRendered,
  }
  await closeFile('大工作表.xlsx')
  await page.locator('#edit').click()
  await wait(120)
  const baseline=await memory(), samples=[baseline]
  let poll=true
  const sampler=(async()=>{while(poll){samples.push(await memory());await wait(100)}})()
  try {
    for (const [name,selector,key] of [['图文笔记.docx','.word-paper','word'],['物资清单.xlsx','.sheet-grid td','excel']]) {
      const viewMs=await opened(resolve('验收样本',name),selector)
      await page.locator('#edit').click()
      await panel.locator(key==='word'?'[contenteditable=\"plaintext-only\"]':'.cell-input:not([readonly])').first().waitFor()
      const editMs=round(await page.evaluate(()=>performance.now()-window.selectedAt))
      results.scenarios[key]={viewMs,editableMs:editMs,openPssMiB:await memory()}
      await closeFile(name);await wait(140)
    }
    async function switchAndType(){
      return page.evaluate(async()=>{
        const start=performance.now()
        Array.from(document.querySelectorAll('[role=tab]')).find(t=>t.textContent==='随笔.md').click()
        await new Promise(requestAnimationFrame)
        if (!document.activeElement.closest('.cm-content')) throw Error('切回 Markdown 后未恢复输入焦点')
        document.execCommand('insertText',false,'验')
        await new Promise(requestAnimationFrame)
        return Math.round((performance.now()-start)*10)/10
      })
    }
    await page.locator('#file').setInputFiles(file('后台.docx'))
    const loadingAtSwitch=await page.locator('#save').isDisabled()
    const whileLoading=await switchAndType()
    await page.getByRole('tab',{name:'后台.docx',exact:true}).click()
    await page.waitForFunction(()=>!document.getElementById('save').disabled,{},{timeout:120000})
    await page.locator('#edit').click()
    await panel.locator('.word-run').first().fill('后台保存修改')
    const dl=page.waitForEvent('download')
    await page.locator('#save').evaluate(n=>n.click())
    const savingAtSwitch=await page.locator('#save').isDisabled()
    const whileSaving=await switchAndType()
    await dl
    results.scenarios.officeBackground={paragraphs:6000,loadWasPending:loadingAtSwitch,saveWasPending:savingAtSwitch,loadSwitchAndInputMs:whileLoading,saveSwitchAndInputMs:whileSaving}
  } finally {poll=false;await sampler}
  results.officeMemory={method:'Chrome process family PSS /proc/smaps_rollup, sampled every 100 ms',baselineMiB:baseline,peakMiB:platform()==='linux'?Math.max(...samples):null}
  assert.deepEqual(errors,[])
  console.log(JSON.stringify(results,null,2))
  if(process.argv[2]) await writeFile(process.argv[2],JSON.stringify(results,null,2)+'\n')
} finally {await app.close();await rm(root,{recursive:true,force:true})}
