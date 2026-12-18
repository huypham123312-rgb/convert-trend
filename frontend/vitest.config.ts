import { defineConfig } from 'vitest/config';
import { svelte } from '@sveltejs/vite-plugin-svelte';

export default defineConfig({
  plugins: [svelte()],
  resolve: { conditions: ['browser'] },
  test: {
    environment: 'jsdom',
    include: ['src/**/*.test.ts'],
    clearMocks: true,
    // Tests that re-import modules after vi.resetModules() take seconds when
    // the machine is busy (e.g. during a Rust build) and hit the 5 s default.
    testTimeout: 30_000,
    setupFiles: ['src/test-setup.ts'],
  },
});
