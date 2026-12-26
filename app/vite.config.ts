import { svelte } from '@sveltejs/vite-plugin-svelte'
import { defineConfig } from 'vitest/config'

export default defineConfig(({ mode }) => ({
  plugins: [svelte()],
  base: './',
  define: { __FAKE_API__: JSON.stringify(mode === 'fake'), __MEASURES_STALLS__: JSON.stringify(process.env.IAMAPI_MESURE === '1') },
  // Les textes sont à la racine du dépôt, communs avec la commande.
  server: { fs: { allow: ['..'] } },
  // Le faux cœur a son propre dossier : il ne peut pas se retrouver dans l'exécutable par une construction oubliée.
  // Rien n'est chargé à distance ; le polyfill de préchargement n'a pas d'utilité ici.
  build: { target: 'es2022', modulePreload: false, outDir: mode === 'fake' ? 'dist-fake' : 'dist', chunkSizeWarningLimit: 800 },
  test: { include: ['src/**/*.test.ts'], environment: 'node' },
}))
