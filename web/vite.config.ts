import { defineConfig } from 'vite';
import { svelte } from '@sveltejs/vite-plugin-svelte';

// En développement (npm run dev), le WebSocket est relayé vers le moteur Rust.
export default defineConfig({
  plugins: [svelte()],
  server: {
    host: true,
    proxy: {
      '/ws': { target: 'ws://localhost:8080', ws: true },
      '/api': { target: 'http://localhost:8080' },
      '/gobos': { target: 'http://localhost:8080' },
    },
  },
});
