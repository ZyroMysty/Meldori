import { defineConfig } from 'vite';
import { svelte } from '@sveltejs/vite-plugin-svelte';

// Feste Port-Nummer, weil tauri.conf.json (devUrl) darauf zeigt.
export default defineConfig({
  plugins: [svelte()],
  clearScreen: false,
  server: {
    port: 5174,
    strictPort: true,
    // Rust-Build, FFmpeg und Testmedien nicht beobachten (sonst EBUSY beim Neubauen unter Windows)
    watch: { ignored: ['**/target/**', '**/third_party/**', '**/test-media/**', '**/src-tauri/**'] },
  },
  build: { target: 'es2022' },
});
