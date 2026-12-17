import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import { cleanup, fireEvent, render, waitFor } from '@testing-library/svelte';
import { tick } from 'svelte';
import { get } from 'svelte/store';
import { defaultOptions, normalizeOptions, SETTINGS_KEY } from './settings';
import { language } from './i18n';
import { dragKey, DRAG_KEY_STORAGE } from './drag-key';

const native = vi.hoisted(() => ({
  open: vi.fn(),
  startDragging: vi.fn(),
  isEnabled: vi.fn(async () => false),
  enable: vi.fn(),
  disable: vi.fn(),
}));
vi.mock('./tauri-bridge', () => ({ isTauri: true }));
vi.mock('@tauri-apps/api/window', () => ({ getCurrentWindow: () => ({ startDragging: native.startDragging }) }));
vi.mock('@tauri-apps/plugin-dialog', () => ({ open: native.open }));
vi.mock('@tauri-apps/plugin-autostart', () => ({ isEnabled: native.isEnabled, enable: native.enable, disable: native.disable }));
vi.mock('./updater', async () => {
  const { writable } = await import('svelte/store');
  return {
    updateStore: writable({ currentVersion: '0.1.0', status: 'idle' }),
    checkForUpdates: vi.fn(), installUpdate: vi.fn(), openReleasePage: vi.fn(),
  };
});
import { checkForUpdates, installUpdate, openReleasePage, updateStore } from './updater';
import OptionsPanel from './OptionsPanel.svelte';

beforeEach(() => { language.set('en'); dragKey.set('shift'); localStorage.clear(); });
afterEach(() => { cleanup(); vi.restoreAllMocks(); vi.clearAllMocks(); });

function mount(options = defaultOptions()) {
  const onSave = vi.fn();
  const onClose = vi.fn();
  return { ...render(OptionsPanel, { options, onSave, onClose }), onSave, onClose };
}

it('responds to every category and the last click during rapid navigation', async () => {
  const view = mount();
  for (const name of ['Image Quality', 'Video & Audio', 'Advanced', 'Shortcuts', 'About', 'General']) {
    await fireEvent.click(view.getByRole('button', { name }));
    expect(view.getByRole('heading', { name })).toBeTruthy();
    expect(view.getByRole('button', { name }).getAttribute('aria-current')).toBe('page');
  }
});

it('Reset changes the draft, Apply persists it, and Save persists then closes', async () => {
  const view = mount(normalizeOptions({ quality: 42, video_codec: 'h265', output_dir: 'C:\\exports' }));
  await fireEvent.click(view.getByRole('button', { name: 'Reset' }));
  expect(view.onSave).not.toHaveBeenCalled();
  await fireEvent.click(view.getByRole('button', { name: 'Apply' }));
  expect(view.onSave).toHaveBeenLastCalledWith(normalizeOptions(defaultOptions()));
  expect(JSON.parse(localStorage.getItem(SETTINGS_KEY)!)).toMatchObject(defaultOptions());
  expect(view.onClose).not.toHaveBeenCalled();
  await fireEvent.click(view.getByRole('button', { name: 'Save' }));
  expect(view.onSave).toHaveBeenCalledTimes(2);
  await waitFor(() => expect(view.onClose).toHaveBeenCalledTimes(1));
});

it.each(['Close settings', 'Escape'])('dismisses without saving via %s', async action => {
  const view = mount();
  if (action === 'Escape') await fireEvent.keyDown(window, { key: 'Escape' });
  else await fireEvent.click(view.getByRole('button', { name: action }));
  await waitFor(() => expect(view.onClose).toHaveBeenCalledTimes(1));
  expect(view.onSave).not.toHaveBeenCalled();
});

it('keeps the dialog usable and shows an error when saving fails', async () => {
  const view = mount();
  vi.spyOn(Storage.prototype, 'setItem').mockImplementationOnce(() => { throw new Error('storage unavailable'); });
  await fireEvent.click(view.getByRole('button', { name: 'Save' }));
  expect(view.getByRole('alert').textContent).toContain('Couldn’t save');
  expect(view.onClose).not.toHaveBeenCalled();
  expect(view.onSave).not.toHaveBeenCalled();
  await fireEvent.click(view.getByRole('button', { name: 'Apply' }));
  expect(view.onSave).toHaveBeenCalledTimes(1);
  expect(view.queryByRole('alert')).toBeNull();
});

it('isolates further edits from the applied options and asks before discarding them', async () => {
  const view = mount();
  const prompt = view.container.querySelector('dialog')!;
  // jsdom does not implement the native dialog methods.
  prompt.showModal = () => { prompt.open = true; };
  prompt.close = () => { prompt.open = false; };
  await fireEvent.click(view.getByRole('button', { name: 'Stop' }));
  await fireEvent.click(view.getByRole('button', { name: 'Apply' }));
  const saved = view.onSave.mock.lastCall![0];
  await fireEvent.click(view.getByRole('button', { name: 'Overwrite' }));
  expect(saved.collision_policy).toBe('fail_if_exists');
  expect(view.getByText('Unsaved changes')).toBeTruthy();
  await fireEvent.keyDown(window, { key: 'Escape' });
  expect(prompt.open).toBe(true);
  await fireEvent.click(view.getByRole('button', { name: 'Keep editing' }));
  expect(prompt.open).toBe(false);
  await fireEvent.click(view.getByRole('button', { name: 'Close settings' }));
  await fireEvent.click(view.getByRole('button', { name: 'Discard changes' }));
  await waitFor(() => expect(view.onClose).toHaveBeenCalledTimes(1));
  expect(view.onSave).toHaveBeenCalledTimes(1);
});

it('finds visible labels and unaccented Vietnamese and keeps keyboard focus when search is cleared', async () => {
  const view = mount();
  const search = view.getByRole('textbox', { name: 'Search settings' });
  view.getByRole('button', { name: 'About' }).focus();
  await fireEvent.keyDown(window, { key: 'f', ctrlKey: true });
  expect(document.activeElement).toBe(search);
  for (const [query, label] of [
    ['appearance', 'Appearance'], ['xuat thu muc', 'Output folder'],
    ['KHOI dong', 'Start with Windows'],
    ['quality jpg avif', 'JPG / AVIF quality'],
  ]) {
    await fireEvent.input(search, { target: { value: query } });
    expect(view.getByText(label)).toBeTruthy();
  }
  await fireEvent.click(view.getByRole('button', { name: 'Clear search' }));
  expect(document.activeElement).toBe(search);
  expect(view.getByRole('heading', { name: 'General' })).toBeTruthy();
});

it('opens project, website, and legal links through the desktop link handler', async () => {
  const view = mount();
  await fireEvent.click(view.getByRole('button', { name: 'Trendiora.com' }));
  expect(openReleasePage).toHaveBeenLastCalledWith('https://trendiora.com');
  await fireEvent.click(view.getByRole('button', { name: 'GitHub' }));
  expect(openReleasePage).toHaveBeenLastCalledWith('https://github.com/huypham123312-rgb/convert-trend');
  await fireEvent.click(view.getByRole('button', { name: 'About' }));
  for (const [name, url] of [
    ['Open GitHub', 'https://github.com/huypham123312-rgb/convert-trend'],
    ['Privacy', 'https://github.com/huypham123312-rgb/convert-trend/blob/main/PRIVACY.md'],
  ]) {
    await fireEvent.click(view.getByRole('button', { name }));
    expect(openReleasePage).toHaveBeenLastCalledWith(url);
  }
});

it('uses the same folder picker and reset actions in normal view and search', async () => {
  const view = mount();
  native.open.mockResolvedValueOnce('C:\\exports');
  await fireEvent.click(view.getByRole('button', { name: 'Browse…' }));
  await waitFor(() => expect(view.getByTitle('Reset to default')).toBeTruthy());
  await fireEvent.click(view.getByTitle('Reset to default'));
  expect(view.queryByText('C:\\exports')).toBeNull();
  await fireEvent.input(view.getByRole('textbox', { name: 'Search settings' }), { target: { value: 'folder' } });
  native.open.mockResolvedValueOnce('C:\\searched');
  await fireEvent.click(view.getByRole('button', { name: 'Browse…' }));
  await waitFor(() => expect(view.getAllByText('C:\\searched')).toHaveLength(2));
  await fireEvent.click(view.getByRole('button', { name: 'Apply' }));
  expect(view.onSave).toHaveBeenLastCalledWith(expect.objectContaining({ output_dir: 'C:\\searched' }));
});

it('clicking controls never starts a native window drag', async () => {
  const view = mount();
  await fireEvent.pointerDown(view.getByRole('button', { name: 'Image Quality' }), { button: 0 });
  await fireEvent.pointerDown(view.getByRole('button', { name: 'Apply' }), { button: 0 });
  await fireEvent.pointerDown(view.getByRole('button', { name: 'Close settings' }).querySelector('path')!, { button: 0 });
  expect(native.startDragging).not.toHaveBeenCalled();
});

it('searches autostart without showing an empty result and clears search on Escape', async () => {
  const view = mount();
  await fireEvent.input(view.getByRole('textbox', { name: 'Search settings' }), { target: { value: 'startup' } });
  expect(view.getByRole('checkbox', { name: 'Start with Windows' })).toBeTruthy();
  expect(view.container.querySelector('.empty-search-card')).toBeNull();
  await fireEvent.keyDown(window, { key: 'Escape' });
  expect(view.getByRole('heading', { name: 'General' })).toBeTruthy();
  expect(view.onClose).not.toHaveBeenCalled();
});

it('toggles and persists the sound effects preference immediately', async () => {
  const view = mount();
  const checkbox = view.getByRole('checkbox', { name: 'Sound Effects' }) as HTMLInputElement;
  expect(checkbox.checked).toBe(true);
  await fireEvent.click(checkbox);
  expect(checkbox.checked).toBe(false);
  expect(localStorage.getItem('vertex.sound-enabled.v1')).toBe('false');
  await fireEvent.click(checkbox);
  expect(checkbox.checked).toBe(true);
  expect(localStorage.getItem('vertex.sound-enabled.v1')).toBe('true');
});

it('switches between Dark and Light mode and persists the theme', async () => {
  const view = mount();
  await fireEvent.click(view.getByRole('button', { name: 'Light' }));
  expect(document.documentElement.dataset.theme).toBe('light');
  expect(localStorage.getItem('vertex.theme.v1')).toBe('light');
  await fireEvent.click(view.getByRole('button', { name: 'Dark' }));
  expect(document.documentElement.dataset.theme).toBe('dark');
  expect(localStorage.getItem('vertex.theme.v1')).toBe('dark');
});

it('keeps update actions connected to their handlers', async () => {
  const view = mount();
  await fireEvent.click(view.getByRole('button', { name: 'About' }));
  await fireEvent.click(view.getByRole('button', { name: 'Check for Updates' }));
  expect(checkForUpdates).toHaveBeenCalledWith(true);
  updateStore.set({ ...get(updateStore), status: 'available' });
  await waitFor(() => expect(view.getByRole('button', { name: 'Update Now' })).toBeTruthy());
  await fireEvent.click(view.getByRole('button', { name: 'Update Now' }));
  expect(installUpdate).toHaveBeenCalledTimes(1);
});

it('shows how to use the app on the first tab, in the chosen language', async () => {
  const view = mount();
  expect(view.getByText('How to use')).toBeTruthy();
  expect(view.getByText(/Drop it on the format you want/)).toBeTruthy();
  language.set('vi');
  await tick();
  expect(view.getByText('Cách dùng')).toBeTruthy();
  expect(view.getByText(/Thả tệp vào định dạng muốn đổi/)).toBeTruthy();
});

it('lets the user pick which key summons the wheel and remembers it', async () => {
  const view = mount();
  expect(view.getByText(/Hold/).textContent).toContain('Shift');
  await fireEvent.click(view.getByRole('button', { name: 'Shortcuts' }));
  await fireEvent.click(view.getByRole('button', { name: 'Ctrl' }));
  await waitFor(() => expect(get(dragKey)).toBe('ctrl'));
  expect(localStorage.getItem(DRAG_KEY_STORAGE)).toBe('ctrl');
  expect(view.getByRole('button', { name: 'Ctrl' }).getAttribute('aria-pressed')).toBe('true');
  await fireEvent.click(view.getByRole('button', { name: 'General' }));
  expect(view.getByText(/the format wheel appears/).textContent).toContain('Ctrl');
});
