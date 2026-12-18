import { beforeEach, expect, it, vi } from 'vitest';
import { get } from 'svelte/store';

const mocks = vi.hoisted(() => ({
  check: vi.fn(),
  notify: vi.fn(async (_title: string, _body: string) => {}),
  version: '1.2.3',
}));

vi.mock('./tauri-bridge', () => ({ isTauri: true, sendDesktopNotification: mocks.notify }));
vi.mock('@tauri-apps/api/app', () => ({ getVersion: async () => mocks.version }));
vi.mock('@tauri-apps/plugin-opener', () => ({ openUrl: vi.fn(async (_url: string) => {}) }));
vi.mock('@tauri-apps/plugin-updater', () => ({ check: mocks.check }));

type Progress = { event: 'Started'; data: { contentLength?: number } }
  | { event: 'Progress'; data: { chunkLength: number } }
  | { event: 'Finished' };

function fakeUpdate(version: string, install: (onEvent: (e: Progress) => void) => Promise<void>) {
  return { version, body: 'notes', date: '2026-12-18', downloadAndInstall: vi.fn(install) };
}

beforeEach(() => {
  vi.resetModules();
  localStorage.clear();
  mocks.version = '1.2.3';
});

it('reports a newer release found by the signed updater', async () => {
  mocks.check.mockResolvedValue(fakeUpdate('1.3.0', async () => {}));
  const { checkForUpdates, updateStore } = await import('./updater');
  await checkForUpdates(true);
  const s = get(updateStore);
  expect(s.currentVersion).toBe('1.2.3');
  expect(s.status).toBe('available');
  expect(s.latestVersion).toBe('1.3.0');
});

it('stays up to date when there is no newer release', async () => {
  mocks.check.mockResolvedValue(null);
  const { checkForUpdates, updateStore } = await import('./updater');
  await checkForUpdates(true);
  expect(get(updateStore).status).toBe('up-to-date');
});

it('shows a network failure only when the user asked', async () => {
  mocks.check.mockRejectedValue(new Error('offline'));
  const { checkForUpdates, updateStore } = await import('./updater');
  await checkForUpdates(false);
  expect(get(updateStore).status).toBe('idle');
  await checkForUpdates(true);
  expect(get(updateStore).status).toBe('error');
  expect(get(updateStore).error).toBe('offline');
});

it('downloads with a percentage, then installs and remembers the old version', async () => {
  const seen: number[] = [];
  let release!: () => void;
  const update = fakeUpdate('1.3.0', onEvent => {
    onEvent({ event: 'Started', data: { contentLength: 200 } });
    onEvent({ event: 'Progress', data: { chunkLength: 50 } });
    onEvent({ event: 'Progress', data: { chunkLength: 150 } });
    onEvent({ event: 'Finished' });
    // On Windows the app exits while installing, so this never settles in real use.
    return new Promise<void>(resolve => { release = resolve; });
  });
  mocks.check.mockResolvedValue(update);
  const { checkForUpdates, installUpdate, updateStore } = await import('./updater');
  await checkForUpdates(true);
  const unsubscribe = updateStore.subscribe(s => { if (s.status === 'downloading') seen.push(s.downloadProgress); });
  const done = installUpdate();
  await vi.waitFor(() => expect(get(updateStore).status).toBe('installing'));
  expect(seen).toContain(25);
  expect(get(updateStore).downloadProgress).toBe(100);
  expect(localStorage.getItem('convert-trend.updated-from.v1')).toBe('1.2.3');
  release();
  await done;
  unsubscribe();
});

it('a rejected signature or failed download is reported and nothing is remembered', async () => {
  mocks.check.mockResolvedValue(fakeUpdate('1.3.0', async () => { throw new Error('signature verification failed'); }));
  const { checkForUpdates, installUpdate, updateStore } = await import('./updater');
  await checkForUpdates(true);
  await installUpdate();
  expect(get(updateStore).status).toBe('error');
  expect(get(updateStore).error).toBe('signature verification failed');
  expect(localStorage.getItem('convert-trend.updated-from.v1')).toBeNull();
});

it('after the installer restarts the app on a newer version, it says the update finished', async () => {
  localStorage.setItem('convert-trend.updated-from.v1', '1.2.3');
  mocks.version = '1.3.0';
  const { announceFinishedUpdate, updateStore } = await import('./updater');
  await announceFinishedUpdate();
  expect(get(updateStore).status).toBe('updated');
  expect(get(updateStore).currentVersion).toBe('1.3.0');
  expect(mocks.notify).toHaveBeenCalledWith('Đã cập nhật xong', 'Convert Trend đã lên phiên bản 1.3.0.');
  expect(localStorage.getItem('convert-trend.updated-from.v1')).toBeNull();
});

it('says nothing when the version did not change', async () => {
  localStorage.setItem('convert-trend.updated-from.v1', '1.2.3');
  mocks.notify.mockClear();
  const { announceFinishedUpdate, updateStore } = await import('./updater');
  await announceFinishedUpdate();
  expect(get(updateStore).status).toBe('idle');
  expect(mocks.notify).not.toHaveBeenCalled();
});

it('opens links using the native desktop opener', async () => {
  const { openUrl } = await import('@tauri-apps/plugin-opener');
  const { openReleasePage } = await import('./updater');
  const browserOpen = vi.spyOn(window, 'open').mockImplementation(() => null);
  await openReleasePage('https://github.com/huypham123312-rgb/convert-trend');
  expect(openUrl).toHaveBeenCalledWith('https://github.com/huypham123312-rgb/convert-trend');
  expect(browserOpen).not.toHaveBeenCalled();
  browserOpen.mockRestore();
});

it('propagates native opener failures so the settings dialog can display them', async () => {
  const { openUrl } = await import('@tauri-apps/plugin-opener');
  const { openReleasePage } = await import('./updater');
  vi.mocked(openUrl).mockRejectedValueOnce(new Error('Could not launch browser'));
  await expect(openReleasePage('https://trendiora.com')).rejects.toThrow('Could not launch browser');
});
