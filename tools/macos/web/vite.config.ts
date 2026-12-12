// One page per Mac app: APP=<tool> builds tools/crates/<tool>/macos/App.tsx into dist/<tool>.
import { defineConfig } from 'vite'
import react from '@vitejs/plugin-react'
import tailwind from '@tailwindcss/vite'
import { resolve } from 'node:path'

const app = process.env.APP ?? 'aostop'
export default defineConfig({
  base: './',
  plugins: [react(), tailwind()],
  // The pages live in the crates, outside this folder: their imports resolve here.
  resolve: {
    dedupe: ['react', 'react-dom'],
    alias: {
      '@app': resolve(import.meta.dirname, `../../crates/${app}/macos/App.tsx`),
      '@kit': resolve(import.meta.dirname, 'src/kit'),
      '@shell': resolve(import.meta.dirname, 'src/shell.tsx'),
    },
  },
  build: { outDir: `dist/${app}`, emptyOutDir: true, modulePreload: false, target: 'safari18', reportCompressedSize: false },
})
