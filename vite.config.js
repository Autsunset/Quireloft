import { defineConfig } from 'vite'

function katexWoff2Only() {
  return {
    name: 'katex-woff2-only',
    enforce: 'pre',
    transform(code, id) {
      if (!id.endsWith('/katex/dist/katex.min.css')) return null
      return code.replace(/,url\(fonts\/[^)]+\.(?:woff|ttf)\)\s*format\("(?:woff|truetype)"\)/g, '')
    },
  }
}

export default defineConfig({
  plugins: [katexWoff2Only()],
  build: {
    rollupOptions: {
      output: {
        manualChunks(id) {
          if (id.includes('/node_modules/@codemirror/lang-cpp/') || id.includes('/node_modules/@lezer/cpp/')) return 'lang-cpp'
          if (id.includes('/node_modules/@codemirror/lang-json/') || id.includes('/node_modules/@lezer/json/')) return 'lang-json'
          if (id.includes('/node_modules/@lezer/')) return 'syntax'
          if (id.includes('/node_modules/@codemirror/') || id.includes('/node_modules/codemirror/')) return 'editor'
          if (id.includes('/node_modules/markdown-it/')) return 'markdown'
        },
      },
    },
  },
})
