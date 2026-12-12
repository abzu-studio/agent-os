// One page per Mac app: APP=<tool> builds tools/crates/<tool>/macos/App.tsx into dist/<tool>.
import { defineConfig, type Plugin } from 'vite'
import react from '@vitejs/plugin-react'
import tailwind from '@tailwindcss/vite'
import { resolve } from 'node:path'

const app = process.env.APP ?? 'aostop'
export default defineConfig({
  base: './',
  plugins: [react(), tailwind(), inline()],
  // The pages live in the crates, outside this folder: their imports resolve here.
  resolve: {
    dedupe: ['react', 'react-dom', '@hugeicons/react', '@hugeicons/core-free-icons'],
    alias: {
      '@app': resolve(import.meta.dirname, `../../crates/${app}/macos/App.tsx`),
      '@kit': resolve(import.meta.dirname, 'src/kit'),
      '@shell': resolve(import.meta.dirname, 'src/shell.tsx'),
    },
  },
  // One file: the app loads it as a string, so no scheme, no fetches, no modules.
  build: {
    outDir: `dist/${app}`, emptyOutDir: true, modulePreload: false, target: 'safari18', reportCompressedSize: false,
    cssCodeSplit: false, assetsInlineLimit: Infinity,
    rolldownOptions: { output: { format: 'iife', inlineDynamicImports: true } },
  },
})

/** Puts the script and the styles into index.html: a classic script at the end of the body. */
function inline(): Plugin {
  return {
    name: 'inline',
    enforce: 'post',
    generateBundle(_, bundle) {
      const html = bundle['index.html'] as { source: string }
      let css = '', js = ''
      for (const [k, f] of Object.entries(bundle)) {
        if (f.type === 'asset' && k.endsWith('.css')) css += f.source
        else if (f.type === 'chunk') js += f.code
        else continue
        delete bundle[k]
      }
      html.source = html.source
        .replace(/<script[^>]*src="[^"]*"[^>]*><\/script>\s*/g, '')
        .replace(/<link rel="stylesheet"[^>]*>\s*/g, '')
        .replace('</head>', () => `<style>${css}</style></head>`)
        .replace('</body>', () => `<script>${js.replaceAll('</script', '<\\/script')}</script></body>`)
    },
  }
}
