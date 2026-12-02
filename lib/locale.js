const dictionaries = { 'zh-CN': null }
const loaders = {
  'zh-Hant': () => import('./locale-zh-Hant.json', { with: { type: 'json' } }),
  en: () => import('./locale-en.json', { with: { type: 'json' } }),
}
let traditional = {}
let english = {}
let languageToken = 0

// Traditional spellings for application labels. Document content and filenames bypass this table.
const spellings = `
与與 两兩 个個 为爲 义義 书書 于於 会會 体體 余餘 侧側 储儲 关關 内內 写寫 击擊
划劃 办辦 动動 区區 单單 占佔 发發 变變 叠疊 台臺 号號 后後 吗嗎 启啓 图圖 块塊
处處 复復 夹夾 宽寬 对對 导導 将將 尔爾 应應 开開 弃棄 当當 录錄 径徑 扩擴 择擇
换換 据據 数數 无無 旧舊 时時 显顯 暂暫 权權 条條 来來 构構 标標 栏欄 档檔 检檢
欧歐 没沒 浅淺 浏瀏 滚滾 点點 热熱 独獨 电電 码碼 确確 笔筆 签籤 简簡 类類 线線
组組 结結 统統 继繼 绪緒 续續 缓緩 编編 缘緣 缩縮 罗羅 腊臘 节節 获獲 观觀 规規
视視 览覽 认認 记記 许許 设設 证證 试試 话話 语語 误誤 请請 读讀 调調 败敗 车車
转轉 软軟 载載 辑輯 输輸 边邊 过過 还還 这這 进進 适適 选選 里裏 键鍵 长長 闭閉
间間 阅閱 随隨 隐隱 韩韓 页頁 项項 顺順 频頻 题題 颜顏 验驗 齐齊
`
const forms = new Map(
  spellings
    .trim()
    .split(/\s+/)
    .map((pair) => [pair[0], pair[1]])
)
let language = 'zh-CN'
let observer
export function systemLanguage(tag = '') {
  if (!/^zh(?:-|$)/i.test(tag)) return 'en'
  if (/^zh-Hans\b/i.test(tag)) return 'zh-CN'
  return /(?:^|-)(?:Hant|TW|HK|MO)(?:-|$)/i.test(tag) ? 'zh-Hant' : 'zh-CN'
}

// These patterns apply only to application-generated status messages. Captured filenames
// and document values are kept verbatim. Nested diagnostics are translated separately.
const messages = [
  [/^第 (\d+) 页$/, n => `Page ${n}`],
  [/^(幻灯片|文档|章节|绘图页) (\d+)$/, (kind, n) => `${ui(kind)} ${n}`],
  [/^文件缺少部件 (.+)$/, p => `Missing document part: ${p}`],
  [/^部件 (.+) 超过当前读取上限。$/, p => `Document part exceeds the read limit: ${p}`],
  [/^部件 (.+) 的 (XML 编码|UTF-16 长度|UTF-16 编码)无效。$/, (p, type) => `Invalid ${type === 'UTF-16 长度' ? 'UTF-16 length' : type.split(' ')[0] + ' encoding'} in ${p}.`],
  [/^(.+) 属于数组公式或数据表，不能单独修改。$/, cell => `${cell} belongs to an array formula or data table and cannot be edited individually.`],
  [/^文件缺少 (.+) 数据流。$/, name => `Missing document stream: ${name}`],
  [/^不支持的编码 (.+)$/, enc => `Unsupported encoding: ${enc}`],
  [/^第 (\d+) \/ (\d+) 页$/, (n, total) => `Page ${n} of ${total}`],
  [/^\/ (\d+) 页$/, n => `/ ${n}`],
  [/^行 (\d+)，列 (\d+)(?: · 索引 (\d+)%)?$/, (line, col, pct) => `Ln ${line}, Col ${col}${pct ? ` · Indexing ${pct}%` : ''}`],
  [/^(\d+) 项$/, n => `${n} ${n === '1' ? 'item' : 'items'}`],
  [/^(\d+) 列$/, n => `${n} columns`],
  [/^(?:第 )?([\d–]+) 行 × (\d+) 列$/, (r,c) => `${r} rows × ${c} columns`],
  [/^已用区域至 (\w+)$/, cell => `Used range ends at ${cell}`],
  [/^显示更多（剩余 (\d+) 项）$/, n => `Show more (${n} remaining)`],
  [/^PDF 第 (\d+) 页$/, n => `PDF page ${n}`],
  [/^正在读取 (DWG|DXF) 图纸…$/, type => `Loading ${type} drawing…`],
  [/^(\d+) 个图元未显示$/, n => `${n} entities omitted`],
  [/^已导入 (\w+)，可另存为 (\w+)$/, (ext,out) => `${ext} imported. Save as ${out}.`],
  [/^文件含有无效的 (.+?) 字节(，无法按此编码读取)?。$/, enc => `This file contains invalid ${enc} bytes.`],
  [/^(.*?) 可点击右下角编码重新打开。$/, reason => `${ui(reason)} Use the encoding menu to reopen this file.`],
  [/^「([\s\S]*)」打开失败：([\s\S]*)$/, (name,reason) => `Could not open “${name}”: ${ui(reason)}`],
  [/^无法打开「([\s\S]*)」：([\s\S]*)$/, (name,reason) => `Could not open “${name}”: ${ui(reason)}`],
  [/^「([\s\S]*)」：([\s\S]*)$/, (name,reason) => `“${name}”: ${ui(reason)}`],
  [/^请使用 (\.[^ ]+) 扩展名。$/, ext => `Use the ${ext} extension.`],
  [/^JSON 格式有误 · 第 (\d+) 行$/, n => `Invalid JSON · Line ${n}`],
  [/^第 (\d+) 行第 (\d+) 列的引号未闭合。$/, (r,c) => `Unclosed quote in row ${r}, column ${c}.`],
  [/^第 (\d+) 行第 (\d+) 列含有未转义的字符。$/, (r,c) => `Unescaped character in row ${r}, column ${c}.`],
  [/^(\S+) 无法表示文档中的部分字符，请选择 UTF-8 等 Unicode 编码。$/, enc => `${enc} cannot represent all characters. Choose a Unicode encoding such as UTF-8.`],
  [/^内置 (\w+) 引擎加载失败。$/, format => `Could not load the built-in ${format} engine.`],
  [/^「([\s\S]*)」的草稿尚未就绪，请稍后再退出。$/, name => `The draft for “${name}” is still being prepared. Please wait before quitting.`],
]
export function ui(source) {
  if (!source || typeof source !== 'string' || language === 'zh-CN') return source
  if (language === 'zh-Hant' && Object.hasOwn(traditional, source)) return traditional[source]
  if (language === 'zh-Hant') return source.replace(/「[^」]*」|[\u3400-\u9fff]/g, c => forms.get(c) || c)
  if (Object.hasOwn(english, source)) return english[source]
  if (!/[\u3400-\u9fff]/.test(source)) return source
  const text = source.trim()
  if (text !== source) return source.replace(text, () => ui(text))
  for (const [pattern, render] of messages) {
    const match = pattern.exec(source)
    if (match) return render(...match.slice(1))
  }
  const option = /^(.*?) (\(.*\))$/.exec(source)
  if (option) return `${option[1] === '简体中文' ? 'Simplified Chinese' : ui(option[1])} ${option[2]}`
  const colon = source.indexOf('：')
  if (colon > 0 && Object.hasOwn(english,source.slice(0,colon))) return `${ui(source.slice(0,colon))}: ${ui(source.slice(colon+1))}`
  if (source.includes(' · ')) return source.split(' · ').map(ui).join(' · ')
  return source
}
export function message(template, ...values) {
  return ui(template).replace(/\{(\d+)\}/g, (_, n) => String(values[n]))
}

// Only chrome owned by the application participates. File and folder rows, sheet names,
// source editors, document paragraphs and publication titles can contain arbitrary text.
const labels = [
  '.brand strong','.file-actions button','#library-toggle','.library-views button','.library-actions button',
  '#empty-state h1','#empty-state p','#empty-state button','#drop-overlay span','#outline','#modes button','#filename label',
  '#filename h2','#filename button','#name-error','#preferences-title span','.group-tools button','.group-grip',
  '.format-tools label','.format-tools select:not([data-format="font"]) option','.format-tools select[data-format="font"] option:disabled',
  '.find-bar button','.find-count','.page-bar > button','.page-bar > span','.word-nav > button','.word-nav > span',
  '.grid-nav > button','.grid-nav > span','select.page-zoom option','.cad-background option','.cell-bar button','.outline h2','.library-hint',
  '.library-hint button','.folder-entries li > button:not(.file-row)','#recent-count','#library-message',
  '.notice','.notice > strong','.notice > p','.notice > button','.pdf-notice','.pdf-password label','.pdf-password button',
  '.pdf-password [role="alert"]','.cad-error strong','.cad-error p','.json-view .notice button',
].join(',')
const controls = [
  labels,'#tabs','.file-actions','#file-library','#library-backdrop','.library-views','#modes','#window-controls',
  '#window-controls button','#settings-nav','#settings-query','#close-settings','#settings','#encoding','#ending',
  '.find-bar input','.format-tools','.format-tools [data-format]','.page-field','.page-bar input','.page-bar select',
  '.word-nav select','.pdf-scroll','.pdf-stack canvas','.tiff-scroll canvas','.cell-bar input','.cell-bar textarea',
  '.sheet-tabs','.pane-divider','.cm-content','.source-editor','.word-run[aria-label]','.cad-canvas',
].join(',')
const originals = new WeakMap()
function translate(node, key, value, write) {
  if (!value) return
  let saved = originals.get(node)
  if (!saved && !/[\u3400-\u9fff]/.test(value)) return
  if (!saved) originals.set(node, saved = new Map())
  const previous = saved.get(key)
  const source = previous?.shown === value ? previous.source : value
  const shown = ui(source)
  saved.set(key, { source, shown })
  if (shown !== value) write(shown)
}
function localizeNode(node) {
  if (node.matches(labels)) for (const child of node.childNodes) {
    if (child.nodeType === 3) translate(child, 'text', child.data, value => { child.data = value })
  }
  for (const attr of ['aria-label','placeholder','title']) {
    if (node.matches('.cad-canvas') && attr === 'aria-label') continue
    translate(node, attr, node.getAttribute(attr), value => node.setAttribute(attr, value))
  }
}
function scan(root) {
  if (root.nodeType === 1 && root.matches(controls)) localizeNode(root)
  root.querySelectorAll(controls).forEach(localizeNode)
}
function observe() {
  if (!observer) {
    observer = new MutationObserver(records => {
      if (language === 'zh-CN') return
      const roots = new Set()
      for (const record of records) {
        const node = record.target.nodeType === 3 ? record.target.parentElement : record.target
        if (!node?.isConnected) continue
        if (record.type !== 'childList' || Array.from(record.addedNodes).some(n => n.nodeType === 3)) {
          if (node.matches(controls)) localizeNode(node)
        }
        if (record.type === 'childList' && !node.closest('.cm-content,.cm-gutters,.grid-scroll tbody,.word-run,.reading-column,.slide-shape')) {
          for (const child of record.addedNodes) if (child.nodeType === 1 && child.isConnected) roots.add(child)
        }
      }
      for (const node of roots) if (!roots.has(node.parentElement)) scan(node)
    })
  }
  observer.observe(document.body, { subtree: true, childList: true, characterData: true, attributes: true, attributeFilter: ['aria-label','title','placeholder'] })
}
function applyLanguage(next) {
  if (next === 'zh-CN') observer?.disconnect()
  else observe()
  if (next !== language) {
    language = next
    document.documentElement.lang = language
    scan(document.body)
    window.dispatchEvent(new Event('quireloft-language'))
  }
}
export function setLanguage(choice, nativeLocale) {
  const next = choice === 'system' ? systemLanguage(nativeLocale || navigator.languages?.[0] || navigator.language) : choice
  const token = ++languageToken
  if (next === 'zh-CN' || Object.hasOwn(dictionaries, next)) {
    applyLanguage(next)
    return
  }
  loaders[next]?.().then(mod => {
    const table = mod.default ?? mod
    dictionaries[next] = table
    if (next === 'zh-Hant') traditional = table
    else if (next === 'en') english = table
    if (token === languageToken) applyLanguage(next)
  }).catch(() => {})
}
