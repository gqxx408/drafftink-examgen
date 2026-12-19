import { defineConfig } from 'vite'
import vue from '@vitejs/plugin-vue'

// 开发态代理到 drafftink-gateway（四合一网关默认 127.0.0.1:8080），
// sharing 路由在网关根路径下（/api/...）；独立部署 item-api 时改成 8081。
export default defineConfig({
  plugins: [vue()],
  build: {
    outDir: 'dist',
  },
  server: {
    port: 5274,
    proxy: {
      '/api': 'http://127.0.0.1:8080',
      '/.well-known': 'http://127.0.0.1:8080',
    },
  },
})
