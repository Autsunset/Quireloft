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
let traditional = false,
  revert = false
export function ui(text) {
  return traditional && text ? text.replace(/「[^」]*」|[\u3400-\u9fff]/g, (c) => forms.get(c) || c) : text
}
const originals = new WeakMap()
const chrome =
  '.file-actions button,#library-toggle,.library-views button,.library-actions button,#empty-state h1,#empty-state p,#empty-state button,#outline,#modes button,#filename label,#filename h2,#filename button,#preferences-title span,.group-tools button,.group-grip,.format-tools button,.format-tools label,.format-tools select,.find-bar button,.find-bar input,.page-bar button,.word-nav button,.grid-nav button,.page-bar option,.word-nav option,.outline h2,#settings,#close-settings,#settings-query,#ending,#encoding,#window-controls button'
function translate(node, key, read, write) {
  const value = read()
  if (!value) return
  let saved = originals.get(node)
  if (!saved) {
    saved = new Map()
    originals.set(node, saved)
  }
  const pair = saved.get(key),
    source = pair?.[1] === value ? pair[0] : value
  const shown = ui(source)
  saved.set(key, [source, shown])
  if (shown !== value) write(shown)
}
export function localizeChrome() {
  if (!traditional && !revert) return
  for (const node of document.querySelectorAll(chrome)) {
    for (const child of node.childNodes)
      if (child.nodeType === 3)
        translate(
          child,
          'text',
          () => child.data,
          (v) => {
            child.data = v
          }
        )
    for (const attr of ['title', 'placeholder', 'aria-label'])
      translate(
        node,
        attr,
        () => node.getAttribute(attr),
        (v) => node.setAttribute(attr, v)
      )
  }
  revert = false
}
export function setLanguage(choice) {
  const system = navigator.languages?.[0] || navigator.language || ''
  const next = choice === 'zh-Hant' || (choice === 'system' && /^zh-(Hant|TW|HK|MO)\b/i.test(system))
  if (next !== traditional) {
    revert = !next
    traditional = next
  }
  document.documentElement.lang = next ? 'zh-Hant' : 'zh-CN'
  localizeChrome()
}
