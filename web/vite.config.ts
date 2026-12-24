import { defineConfig } from 'vite';
import { svelte } from '@sveltejs/vite-plugin-svelte';
import tailwindcss from '@tailwindcss/vite';

export default defineConfig({
  optimizeDeps: { include: ["leaflet", "marked", "dompurify"] },
  plugins: [
    tailwindcss(),
    svelte(),
  ],
  server: {
    port: 5173,
    proxy: {
      '/media': 'http://127.0.0.1:8090',
      '/sdp': 'http://127.0.0.1:8090',
      '/systems': 'http://127.0.0.1:8090',
      '/incidents': 'http://127.0.0.1:8090',
      '/recordings': 'http://127.0.0.1:8090',
      '/ice-servers': 'http://127.0.0.1:8090',
      '/summary': 'http://127.0.0.1:8090',
      '/activity': 'http://127.0.0.1:8090',
      '/api': 'http://127.0.0.1:8090',
    },
  },
});
