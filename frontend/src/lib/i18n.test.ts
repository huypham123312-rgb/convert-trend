import { afterEach, expect, it, vi } from 'vitest';
import { get } from 'svelte/store';

afterEach(() => { vi.unstubAllGlobals(); vi.resetModules(); localStorage.clear(); });

it('defaults to Vietnamese even on an English Windows', async () => {
  vi.stubGlobal('navigator', { ...navigator, language: 'en-US' });
  localStorage.clear();
  const { language } = await import('./i18n');
  expect(get(language)).toBe('vi');
});

it('keeps the language the user picked', async () => {
  localStorage.setItem('vertex.language', 'en');
  const { language } = await import('./i18n');
  expect(get(language)).toBe('en');
});
