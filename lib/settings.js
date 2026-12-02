import { encodings, endings } from './text.js'
import { invoke } from '@tauri-apps/api/core'
import { desktop } from './files.js'
import { ui, setLanguage } from './locale.js'
import { version } from '../package.json'

const oldKey = 'quireloft.text-defaults'
const storageKey = 'quireloft.preferences'
const byId = (id) => document.getElementById(id)
const sizes = (values) => Object.fromEntries(values.map((n) => [String(n), `${n} px`]))
const toggled = (id, label, description, initial, native = false) => ({ id, label, description, initial, native })
const choice = (id, label, description, initial, options, native = false) => ({
  id,
  label,
  description,
  initial,
  options,
  native,
})
const categories = [
  [
    '通用',
    'M3 7h5m5 0h8M3 17h10m5 0h3M13 7a2.5 2.5 0 1 1-5 0 2.5 2.5 0 0 1 5 0Zm5 10a2.5 2.5 0 1 1-5 0 2.5 2.5 0 0 1 5 0Z',
    [
      [
        '语言',
        [
          choice('language', '界面语言', '', 'system', {
            system: '跟随系统',
            'zh-CN': '简体中文',
            'zh-Hant': '繁體中文',
            en: 'English',
          }),
        ],
      ],
      [
        '启动',
        [
          toggled('restore', '恢复上次的目录', '启动时重新打开上次的目录和标签页', true, true),
          toggled('startNew', '启动时新建文件', '没有可恢复的内容时直接新建文档', false),
          toggled('geometry', '记住窗口位置', '新窗口沿用上次关闭时的大小和位置', true, true),
        ],
      ],
      [
        '保存与退出',
        [
          choice(
            'autoSave',
            '自动保存',
            '自动写回已有路径的文档',
            'off',
            { off: '关闭', switch: '切换标签或应用时', blur: '切换应用时' },
            true
          ),
          toggled('hotExit', '热退出', '退出时保留草稿，下次启动时恢复未保存的修改', true, true),
          toggled('confirmClose', '关闭前确认', '关闭窗口或退出前先确认', false),
        ],
      ],
    ],
  ],
  [
    '外观',
    'M12 3a9 9 0 1 0 0 18 9 9 0 0 0 0-18Zm0 0v18',
    [
      ['界面', [choice('theme', '主题', '', 'system', { system: '跟随系统', light: '浅色', dark: '深色' })]],
      [
        '阅读',
        [choice('readSize', '正文字号', '用于 Markdown 和电子书阅读视图', '16', sizes([14, 16, 18, 20, 24]))],
      ],
    ],
  ],
  [
    '编辑器',
    'm8 7-5 5 5 5m8-10 5 5-5 5m-3-13-2 16',
    [
      [
        '源码显示',
        [
          choice('fontSize', '编辑器字号', '', '14', sizes([12, 13, 14, 15, 16, 18, 20, 24])),
          toggled('lineNumbers', '显示行号', '在源码左侧显示行号', true),
          toggled('wrap', '自动折行', '长行在编辑区内换行显示', false),
        ],
      ],
    ],
  ],
  [
    '文件',
    'M7 5H5a2 2 0 0 0-2 2v12m5-16h7l5 5v11a2 2 0 0 1-2 2H9a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2Zm6 0v6h6',
    [
      [
        '新建文本文件',
        [
          choice('encoding', '默认编码', '用于此后新建的文档', 'utf-8', encodings),
          choice('ending', '默认换行符', '', 'LF', { LF: 'LF', CRLF: 'CRLF', CR: 'CR' }),
        ],
      ],
    ],
  ],
  [
    'Markdown',
    'M3 5h18v14H3zM6 15V9l3 3 3-3v6m5-6v6m-2-2 2 2 2-2',
    [
      [
        '打开文档',
        [
          choice('mdMode', '默认视图', '打开 Markdown 文件时使用', 'edit', {
            edit: '编辑',
            read: '阅读',
            split: '分栏',
          }),
          toggled('outline', '显示文档目录', '阅读或分栏时显示标题目录', true),
        ],
      ],
    ],
  ],
  [
    '格式化',
    'M3 6h18M7 10h10M3 14h18M7 18h7',
    [
      [
        '缩进',
        [choice('tabSize', '制表符宽度', '每个 Tab 在源码中占用的列数', '4', { 2: '2 列', 4: '4 列', 8: '8 列' })],
      ],
    ],
  ],
  [
    '快捷键',
    'M2 6h20v12H2zM5 9h1m2 0h1m2 0h1m2 0h1m2 0h1M6 14h1m2 0h7',
    [
      [
        '文件',
        [
          ['打开文件', 'Ctrl+O'],
          ['打开文件夹', 'Ctrl+Shift+O'],
          ['新建文档', 'Ctrl+N'],
          ['保存', 'Ctrl+S'],
          ['另存为', 'Ctrl+Shift+S'],
          ['关闭标签', 'Ctrl+W'],
        ].map(([label, value]) => ({ label, value })),
      ],
      [
        '导航',
        [
          { label: '查找文字', value: 'Ctrl+F' },
          { label: '下一个标签', value: 'Ctrl+Tab' },
          { label: '上一个标签', value: 'Ctrl+Shift+Tab' },
        ],
      ],
    ],
  ],
  [
    '关于',
    'M12 3a9 9 0 1 0 0 18 9 9 0 0 0 0-18Zm0 7v7m0-11v1',
    [
      [
        '页间 Quireloft',
        [
          { label: '版本', value: version },
          { label: '许可证', value: 'GNU GPL v3.0 或更高版本' },
        ],
      ],
    ],
  ],
]
const definitions = categories
  .flatMap(([, , groups]) => groups.flatMap(([, rows]) => rows))
  .filter((row) => row.id)
function readPreferences() {
  let stored = {},
    old = {}
  try {
    stored = JSON.parse(localStorage.getItem(storageKey)) || {}
    old = JSON.parse(localStorage.getItem(oldKey)) || {}
  } catch {
    /* First start or unavailable storage. */
  }
  stored.encoding ??= old.encoding
  stored.ending ??= endings[old.ending]
  return Object.fromEntries(
    definitions.map(({ id, initial, options }) => [
      id,
      (options ? Object.hasOwn(options, stored[id]) : typeof stored[id] === 'boolean') ? stored[id] : initial,
    ])
  )
}
export const preferences = readPreferences()
const systemTheme = matchMedia('(prefers-color-scheme: dark)')
let nativeLocale
function applyAppearance() {
  setLanguage(preferences.language, nativeLocale)
  const root = document.documentElement
  const dark = preferences.theme === 'system' ? systemTheme.matches : preferences.theme === 'dark'
  root.dataset.theme = dark ? 'dark' : 'light'
  const meta = document.querySelector('meta[name="theme-color"]')
  if (meta) meta.content = dark ? '#292a29' : '#f6f5f4'
  root.style.setProperty('--editor-size', `${preferences.fontSize}px`)
  root.style.setProperty('--reading-size', `${preferences.readSize}px`)
  root.classList.toggle('hide-line-numbers', !preferences.lineNumbers)
}
function icon(path) {
  const svg = document.createElementNS('http://www.w3.org/2000/svg', 'svg')
  svg.setAttribute('viewBox', '0 0 24 24')
  svg.setAttribute('aria-hidden', 'true')
  const stroke = document.createElementNS(svg.namespaceURI, 'path')
  stroke.setAttribute('d', path)
  svg.append(stroke)
  return svg
}
function node(tag, text, cls) {
  const el = document.createElement(tag)
  if (text) el.textContent = ui(text)
  if (cls) el.className = cls
  return el
}
export function setupSettings(changed, report) {
  const dialog = byId('preferences'),
    query = byId('settings-query'),
    nav = byId('settings-nav'),
    content = byId('settings-content')
  let section = '通用'
  function rowControl(row) {
    const { id, options, label, description, native, value } = row
    const box = node('div', '', 'setting-row'),
      labelBox = node('div', '', 'setting-copy')
    const title = node(id ? 'label' : 'span', label)
    labelBox.append(title)
    box.append(labelBox)
    if (!id) {
      box.append(node(section === '快捷键' ? 'kbd' : 'span', value, 'setting-value'))
      return box
    }
    const input = node(options ? 'select' : 'input')
    input.id = `pref-${id}`
    title.htmlFor = input.id
    const detail = native && !desktop ? [description, '桌面版可用'].filter(Boolean).join(' · ') : description
    if (detail) {
      const hint = node('small', detail)
      hint.id = `${input.id}-hint`
      labelBox.append(hint)
      input.setAttribute('aria-describedby', hint.id)
    }
    if (options) {
      for (const [key, text] of Object.entries(options)) input.add(new Option(ui(text), key))
      input.value = preferences[id]
    } else {
      input.type = 'checkbox'
      input.setAttribute('role', 'switch')
      input.checked = preferences[id]
    }
    input.disabled = native && !desktop
    input.onchange = () => {
      const next = options ? input.value : input.checked
      try {
        localStorage.setItem(storageKey, JSON.stringify({ ...preferences, [id]: next }))
      } catch {
        report('无法保存设置，请检查本地存储空间。')
        draw()
        return
      }
      preferences[id] = next
      applyAppearance()
      changed(id)
      if (id === 'language') {
        draw()
        byId('pref-language')?.focus()
      }
    }
    box.append(input)
    return box
  }
  function draw() {
    nav.replaceChildren()
    content.replaceChildren()
    const search = query.value.trim().toLowerCase()
    byId('settings-section').textContent = ui(search ? '搜索结果' : section)
    for (const [name, path, groups] of categories) {
      const b = node('button')
      b.type = 'button'
      b.append(icon(path), node('span', name))
      if (!search && name === section) b.setAttribute('aria-current', 'page')
      b.onclick = () => {
        section = name
        query.value = ''
        draw()
        nav.querySelector('[aria-current]')?.focus()
      }
      nav.append(b)
      if (!search && name !== section) continue
      for (const [group, rows] of groups) {
        const matched = search
          ? rows.filter((row) => {
              const text = [
                name,
                group,
                row.label,
                row.description,
                row.value,
                ...Object.values(row.options || {}),
              ]
                .filter(Boolean)
                .map(value => `${value} ${ui(value)}`)
                .join(' ')
                .toLowerCase()
              return text.includes(search)
            })
          : rows
        if (!matched.length) continue
        const heading = node('h3', search ? `${name} · ${group}` : group)
        const list = node('div', '', 'setting-list')
        list.append(...matched.map(rowControl))
        content.append(heading, list)
      }
    }
    if (!content.childElementCount) content.append(node('p', '没有匹配的设置。', 'settings-empty'))
    content.scrollTop = 0
  }
  query.oninput = draw
  byId('close-settings').onclick = () => dialog.close()
  byId('settings').onclick = () => {
    query.value = ''
    section = '通用'
    draw()
    dialog.showModal()
    query.focus()
  }
  dialog.addEventListener('close', () => byId('settings').focus({ preventScroll: true }))
  async function systemChanged() {
    if (desktop) nativeLocale = await invoke('system_ui_language').catch(() => null)
    if (preferences.language === 'system') {
      applyAppearance()
      if (dialog.open) draw()
      changed('language')
    }
  }
  window.addEventListener('quireloft-language', () => {
    if (dialog.open) {
      const focusLang = document.activeElement?.id === 'pref-language'
      draw()
      if (focusLang) byId('pref-language')?.focus()
    }
    changed('language')
  })
  window.addEventListener('languagechange', systemChanged)
  if (desktop) void systemChanged()
  systemTheme.addEventListener('change', () => {
    if (preferences.theme === 'system') {
      applyAppearance()
      changed('theme')
    }
  })
  applyAppearance()
  return {
    get defaults() {
      return {
        encoding: preferences.encoding,
        ending: Object.keys(endings).find((e) => endings[e] === preferences.ending),
        mixed: false,
      }
    },
  }
}
