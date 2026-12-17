import { defineConfig } from 'vite'
import react from '@vitejs/plugin-react'

export default defineConfig({
  plugins: [
    react(),
    {
      name: 'zhifu-content-policy',
      apply: 'build',
      transformIndexHtml() {
        return [{
          tag: 'meta',
          injectTo: 'head-prepend',
          attrs: {
            'http-equiv': 'Content-Security-Policy',
            content: "default-src 'self'; img-src 'self' blob:; style-src 'self' 'unsafe-inline'; object-src 'none'; form-action 'self'; base-uri 'none'",
          },
        }]
      },
    },
  ],
  server: { proxy: { '/api': 'http://127.0.0.1:8080' } },
})
