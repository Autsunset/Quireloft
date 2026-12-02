import { chromium } from 'playwright-core'
import { preview } from 'vite'
import { access } from 'node:fs/promises'
import { join } from 'node:path'

export const wait = ms => new Promise(resolve => setTimeout(resolve, ms))
export async function browserSession() {
  const server=await preview({preview:{host:'127.0.0.1',port:0},logLevel:'error'})
  const url=`http://127.0.0.1:${server.httpServer.address().port}`
  const candidates=[process.env.QUIRELOFT_CHROME,'/usr/bin/google-chrome','/usr/bin/chromium',
    join(process.env['ProgramFiles(x86)']??'', 'Microsoft','Edge','Application','msedge.exe'),
    '/Applications/Google Chrome.app/Contents/MacOS/Google Chrome'].filter(Boolean)
  let executablePath
  for (const p of candidates) { try {await access(p);executablePath=p;break} catch {} }
  let launched
  try {
    launched=await chromium.launchServer({executablePath,headless:true,args:['--no-sandbox']})
    const browser=await chromium.connect(launched.wsEndpoint())
    const context=await browser.newContext({locale:'zh-CN',viewport:{width:1100,height:780},acceptDownloads:true})
    const page=await context.newPage()
    return {browser,context,page,url,pid:launched.process().pid,async close(){await browser.close();await launched.close();await server.close()}}
  } catch(error) {await launched?.close();await server.close();throw error}
}
