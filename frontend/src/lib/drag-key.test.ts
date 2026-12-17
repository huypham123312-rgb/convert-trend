import { afterEach, expect, it, vi } from 'vitest';
import { get } from 'svelte/store';

afterEach(() => { vi.resetModules(); localStorage.clear(); });

it('starts on Shift when nothing was saved', async () => {
  const { dragKey } = await import('./drag-key');
  expect(get(dragKey)).toBe('shift');
});

it('ignores a saved value it does not offer', async () => {
  localStorage.setItem('convert-trend.drag-key.v1', 'capslock');
  const { dragKey } = await import('./drag-key');
  expect(get(dragKey)).toBe('shift');
});

it('restores the saved key', async () => {
  localStorage.setItem('convert-trend.drag-key.v1', 'alt');
  const { dragKey } = await import('./drag-key');
  expect(get(dragKey)).toBe('alt');
});
