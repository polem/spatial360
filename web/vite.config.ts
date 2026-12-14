import { svelte } from '@sveltejs/vite-plugin-svelte'
import tailwindcss from '@tailwindcss/vite'
import { defineConfig } from 'vite'

export default defineConfig({
  base: '/spatial360/app/',
  plugins: [svelte(), tailwindcss()],
  server: { fs: { allow: ['..'] } },
  // ffmpeg.wasm starts its own module worker, which dependency pre-bundling breaks.
  optimizeDeps: { exclude: ['@ffmpeg/ffmpeg'] },
})
