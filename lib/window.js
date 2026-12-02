import { ui } from './locale.js'
import { invoke, isTauri } from '@tauri-apps/api/core'
import { getCurrentWindow, availableMonitors } from '@tauri-apps/api/window'
import { PhysicalPosition, PhysicalSize } from '@tauri-apps/api/dpi'
import { nativeItem } from './library-files.js'

async function setupTitlebar(win, report) {
  if (await win.isDecorated()) return
  const controls = document.getElementById('window-controls')
  const maximize = document.getElementById('maximize')
  const syncMaximized = async () => {
    const maximized = await win.isMaximized()
    maximize.toggleAttribute('data-maximized', maximized)
    maximize.title = maximized ? '还原窗口' : '最大化窗口'
    maximize.setAttribute('aria-label', maximize.title)
  }
  document.getElementById('minimize').onclick = () => win.minimize().catch(report)
  maximize.onclick = () => win.toggleMaximize().catch(report)
  document.getElementById('close-window').onclick = () => win.close().catch(report)
  controls.closest('.app-bar').setAttribute('data-tauri-drag-region', 'deep')
  controls.hidden = false
  let timer
  await win.onResized(() => {
    clearTimeout(timer)
    timer = setTimeout(() => syncMaximized().catch(report), 70)
  })
  await syncMaximized()
}

async function windowGeometry(win, preferences) {
  const key = 'quireloft.window'
  let bounds
  if (preferences.geometry) {
    try { bounds = JSON.parse(localStorage.getItem(key)) } catch { /* Use the initial size. */ }
    if (bounds && [bounds.x,bounds.y,bounds.width,bounds.height].every(Number.isFinite)) {
      const monitors = await availableMonitors()
      const area = monitors.map(m=>m.workArea).find(({position:p,size:s}) =>
        bounds.x + bounds.width > p.x + 60 && bounds.x < p.x + s.width - 60 && bounds.y >= p.y && bounds.y < p.y + s.height - 25)
      if (area) {
        await win.setSize(new PhysicalSize(Math.min(bounds.width,area.size.width),Math.min(bounds.height,area.size.height)))
        await win.setPosition(new PhysicalPosition(bounds.x,bounds.y))
      }
    }
    if (bounds?.maximized && !await win.isMaximized()) await win.toggleMaximize()
  }
  let timer
  const capture = async () => {
    if (!preferences.geometry) { localStorage.removeItem(key); return }
    if (await win.isMinimized()) return
    if (!await win.isMaximized()) {
      const [p,s] = await Promise.all([win.outerPosition(),win.innerSize()])
      bounds = { x:p.x,y:p.y,width:s.width,height:s.height,maximized:false }
    } else bounds = { ...(bounds ?? {}),maximized:true }
    localStorage.setItem(key, JSON.stringify(bounds))
  }
  const later = () => { clearTimeout(timer); timer = setTimeout(() => capture().catch(()=>{}),200) }
  await Promise.all([win.onMoved(later),win.onResized(later)])
  await capture()
  return capture
}

export async function watchWindow(onDrop, mayClose, report, preferences, startup) {
  if (!isTauri()) return
  const win = getCurrentWindow()
  const syncTitle = () => win.setTitle(ui('页间 · Quireloft')).catch(report)
  window.addEventListener('quireloft-language', syncTitle)
  await syncTitle()
  let capture
  let confirming = false
  await win.onCloseRequested(async event => {
    event.preventDefault()
    if (confirming) return
    confirming = true
    try { if (await mayClose()) { await capture?.().catch(()=>{}); await win.destroy() } }
    catch (error) { report(error) }
    finally { confirming = false }
  })
  const openPaths = async paths => {
    if (!paths.length) return false
    const rows = await invoke('inspect_paths', { paths })
    return onDrop(rows.map(row => nativeItem(row.path, row.folder)))
  }
  const takeLaunchFiles = async () => openPaths(await invoke('take_launch_files'))
  await startup()
  const results = await Promise.all([
    setupTitlebar(win, report),
    win.listen('launch-files', () => takeLaunchFiles().catch(report)).then(takeLaunchFiles),
    win.onDragDropEvent(({ payload }) => {
      const overlay = document.getElementById('drop-overlay')
      if (payload.type === 'enter' || payload.type === 'over') { if (overlay) overlay.hidden = false }
      else if (payload.type === 'leave') { if (overlay) overlay.hidden = true }
      else if (payload.type === 'drop') {
        if (overlay) overlay.hidden = true
        openPaths(payload.paths).catch(report)
      }
    }),
    windowGeometry(win, preferences).then(fn=>{capture=fn}).catch(report),
  ])
  return results[1]
}
