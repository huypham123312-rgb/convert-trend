import { expect, it, vi } from 'vitest';
import { get } from 'svelte/store';

vi.mock('./tauri-bridge', () => ({ isTauri: true }));
vi.mock('@tauri-apps/api/app', () => ({ getVersion: async () => '1.2.3' }));
vi.mock('@tauri-apps/plugin-opener', () => ({ openUrl: vi.fn(async (_url: string) => {}) }));

const REPO = 'https://github.com/huypham123312-rgb/convert-trend';

function mockRelease(body: Record<string, unknown>, status = 200) {
  return vi.spyOn(globalThis, 'fetch').mockResolvedValue(new Response(JSON.stringify(body), { status }));
}

it('reports a newer release with its installer link', async () => {
  const fetch = mockRelease({
    tag_name: 'v1.3.0',
    body: 'notes',
    html_url: `${REPO}/releases/tag/v1.3.0`,
    assets: [{ name: 'ConvertTrend_1.3.0_x64-setup.exe', browser_download_url: `${REPO}/releases/download/v1.3.0/ConvertTrend_1.3.0_x64-setup.exe` }],
  });
  const { checkForUpdates, updateStore } = await import('./updater');
  await checkForUpdates(true);
  expect(fetch).toHaveBeenCalledWith('https://api.github.com/repos/huypham123312-rgb/convert-trend/releases/latest', expect.anything());
  const s = get(updateStore);
  expect(s.currentVersion).toBe('1.2.3');
  expect(s.status).toBe('available');
  expect(s.latestVersion).toBe('1.3.0');
  expect(s.directDownloadUrl).toBe(`${REPO}/releases/download/v1.3.0/ConvertTrend_1.3.0_x64-setup.exe`);
  fetch.mockRestore();
});

it('stays up to date when the latest release is the running version', async () => {
  const fetch = mockRelease({ tag_name: 'v1.2.3', html_url: `${REPO}/releases/tag/v1.2.3`, assets: [] });
  const { checkForUpdates, updateStore } = await import('./updater');
  await checkForUpdates(true);
  expect(get(updateStore).status).toBe('up-to-date');
  fetch.mockRestore();
});

it('never opens a download link outside the repo', async () => {
  const { openUrl } = await import('@tauri-apps/plugin-opener');
  const fetch = mockRelease({
    tag_name: 'v9.0.0',
    html_url: 'https://evil.example/release',
    assets: [{ name: 'setup.exe', browser_download_url: 'https://evil.example/setup.exe' }],
  });
  const { checkForUpdates, installUpdate, updateStore } = await import('./updater');
  await checkForUpdates(true);
  expect(get(updateStore).directDownloadUrl).toBeNull();
  await installUpdate();
  expect(openUrl).toHaveBeenLastCalledWith(`${REPO}/releases/latest`);
  fetch.mockRestore();
});

it('shows a network failure only when the user asked', async () => {
  const fetch = vi.spyOn(globalThis, 'fetch').mockRejectedValue(new Error('offline'));
  const { checkForUpdates, updateStore } = await import('./updater');
  await checkForUpdates(false);
  expect(get(updateStore).status).toBe('idle');
  await checkForUpdates(true);
  expect(get(updateStore).status).toBe('error');
  expect(get(updateStore).error).toBe('offline');
  fetch.mockRestore();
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
  const browserOpen = vi.spyOn(window, 'open').mockImplementation(() => null);
  vi.mocked(openUrl).mockRejectedValueOnce(new Error('Could not launch browser'));
  await expect(openReleasePage('https://trendiora.com')).rejects.toThrow('Could not launch browser');
  expect(browserOpen).not.toHaveBeenCalled();
  browserOpen.mockRestore();
});

it('reports a failed manual update link instead of rejecting the button handler', async () => {
  const { openUrl } = await import('@tauri-apps/plugin-opener');
  const { installUpdate, updateStore } = await import('./updater');
  updateStore.update(s => ({ ...s, directDownloadUrl: 'https://github.com/huypham123312-rgb/convert-trend/releases/latest' }));
  vi.mocked(openUrl).mockRejectedValueOnce(new Error('Could not launch browser'));
  await expect(installUpdate()).resolves.toBeUndefined();
  expect(get(updateStore).status).toBe('error');
  expect(get(updateStore).error).toBe('Could not launch browser');
});
