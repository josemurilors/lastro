import react from '@vitejs/plugin-react'
import { defineConfig } from 'vite'

export default defineConfig({
  plugins: [react()],
  // Fonte pequena viraria `data:`, que a CSP (default-src 'self') barra.
  build: { assetsInlineLimit: 0 },
})
