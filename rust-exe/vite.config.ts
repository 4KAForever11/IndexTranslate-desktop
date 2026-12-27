import { defineConfig } from 'vite'
import vue from '@vitejs/plugin-vue'
import { readdirSync, readFileSync } from 'node:fs'

export default defineConfig({
  plugins: [vue(), {
    name: 'pdf-cmaps',
    apply: 'build',
    generateBundle() {
      const path = 'node_modules/pdfjs-dist/cmaps/'
      for (const name of readdirSync(path)) {
        this.emitFile({type: 'asset', fileName: 'cmaps/'+name, source: readFileSync(path+name)})
      }
    },
  }],
  clearScreen: false,
  server: {
    host: '127.0.0.1',
    port: 1420,
    strictPort: true,
    watch: { ignored: ['**/src-tauri/**'] },
  },
})
