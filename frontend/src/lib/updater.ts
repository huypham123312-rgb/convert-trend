import { writable, get } from 'svelte/store';
import { clean, coerce, compare, valid } from 'semver';
import type { Update } from '@tauri-apps/plugin-updater';
import { isTauri, sendDesktopNotification } from './tauri-bridge';
import { t } from './i18n';

export interface UpdateInfo {
  status: 'idle' | 'checking' | 'up-to-date' | 'available' | 'downloading' | 'installing' | 'updated' | 'error';
  currentVersion: string;
  latestVersion: string;
  version?: string | null;
  releaseNotes: string;
  publishedAt: string;
  downloadProgress: number; // 0 to 100
  bytesDownloaded: number;
  totalBytes: number;
  error: string | null;
  directDownloadUrl: string | null;
}

const GITHUB_REPO = 'huypham123312-rgb/convert-trend';
const APP_VERSION = '0.1.4';
/** Version that started a self-update; read on the next launch to say it finished. */
const UPDATED_FROM_KEY = 'convert-trend.updated-from.v1';

export const updateStore = writable<UpdateInfo>({
  status: 'idle',
  currentVersion: APP_VERSION,
  latestVersion: APP_VERSION,
  version: null,
  releaseNotes: '',
  publishedAt: '',
  downloadProgress: 0,
  bytesDownloaded: 0,
  totalBytes: 0,
  error: null,
  directDownloadUrl: null,
});

let pending: Update | null = null;
let checkInFlight: Promise<void> | null = null;

export function checkForUpdates(manual = false): Promise<void> {
  if (checkInFlight) return checkInFlight;
  const status = get(updateStore).status;
  if (status === 'downloading' || status === 'installing') return Promise.resolve();
  checkInFlight = performUpdateCheck(manual).finally(() => { checkInFlight = null; });
  return checkInFlight;
}

/**
 * Compare two semver strings (e.g. "0.1.1" vs "0.1.0").
 * Returns 1 if vA > vB, -1 if vA < vB, 0 if equal.
 */
export function compareVersions(a: string, b: string): number {
  const normA = valid(clean(a)) ?? coerce(a)?.version ?? null;
  const normB = valid(clean(b)) ?? coerce(b)?.version ?? null;
  if (!normA || !normB) return 0;
  return compare(normA, normB);
}

/**
 * Asks the public repo's `latest.json` (through the Tauri updater) whether a
 * newer version exists. The request carries nothing about the user.
 */
async function performUpdateCheck(manual: boolean): Promise<void> {
  updateStore.update(s => ({ ...s, status: 'checking', error: null }));
  try {
    if (!isTauri) {
      updateStore.update(s => ({ ...s, status: 'up-to-date' }));
      return;
    }
    const { getVersion } = await import('@tauri-apps/api/app');
    const currentVersion = await getVersion();
    const { check } = await import('@tauri-apps/plugin-updater');
    const update = await check({ timeout: 15000 });
    pending = update;
    if (update && compareVersions(update.version, currentVersion) > 0) {
      updateStore.set({
        status: 'available',
        currentVersion,
        latestVersion: update.version,
        version: update.version,
        releaseNotes: update.body ?? '',
        publishedAt: update.date ?? '',
        downloadProgress: 0,
        bytesDownloaded: 0,
        totalBytes: 0,
        error: null,
        directDownloadUrl: `https://github.com/${GITHUB_REPO}/releases/tag/v${update.version}`,
      });
    } else {
      updateStore.update(s => ({ ...s, currentVersion, status: 'up-to-date', latestVersion: currentVersion, version: null }));
    }
  } catch (err: unknown) {
    console.error('[Updater] Check failed:', err);
    updateStore.update(s => ({
      ...s,
      status: manual ? 'error' : 'idle',
      error: manual ? errorText(err) : null,
    }));
  }
}

function errorText(err: unknown): string {
  if (err instanceof Error && err.message) return err.message;
  if (typeof err === 'string' && err) return err;
  return get(t)('Không thể kết nối đến máy chủ cập nhật.');
}

/**
 * Downloads the new installer with progress, checks its signature against the
 * key built into the app, then installs it silently. On Windows the app exits
 * here and the installer starts it again on the new version.
 */
export async function installUpdate(): Promise<void> {
  const update = pending;
  if (!update) {
    await openReleasePage(get(updateStore).directDownloadUrl ?? undefined).catch(() => {});
    return;
  }
  let total = 0;
  let received = 0;
  updateStore.update(s => ({ ...s, status: 'downloading', downloadProgress: 0, bytesDownloaded: 0, totalBytes: 0, error: null }));
  try {
    localStorage.setItem(UPDATED_FROM_KEY, get(updateStore).currentVersion);
    await update.downloadAndInstall(event => {
      if (event.event === 'Started') {
        total = event.data.contentLength ?? 0;
        updateStore.update(s => ({ ...s, totalBytes: total }));
      } else if (event.event === 'Progress') {
        received += event.data.chunkLength;
        const percent = total > 0 ? Math.min(100, Math.floor((received / total) * 100)) : 0;
        updateStore.update(s => ({ ...s, bytesDownloaded: received, downloadProgress: percent }));
      } else if (event.event === 'Finished') {
        updateStore.update(s => ({ ...s, status: 'installing', downloadProgress: 100 }));
      }
    });
  } catch (err: unknown) {
    localStorage.removeItem(UPDATED_FROM_KEY);
    console.error('[Updater] Install failed:', err);
    updateStore.update(s => ({ ...s, status: 'error', error: errorText(err) }));
  }
}

/**
 * Called once at startup: if the previous run started a self-update and this
 * run is newer, say so in the About card and with a desktop notification.
 */
export async function announceFinishedUpdate(): Promise<void> {
  const from = localStorage.getItem(UPDATED_FROM_KEY);
  if (!from) return;
  localStorage.removeItem(UPDATED_FROM_KEY);
  let current = get(updateStore).currentVersion;
  if (isTauri) {
    const { getVersion } = await import('@tauri-apps/api/app');
    current = await getVersion();
  }
  if (compareVersions(current, from) <= 0) return;
  updateStore.update(s => ({ ...s, status: 'updated', currentVersion: current, latestVersion: current, version: null }));
  const tr = get(t);
  await sendDesktopNotification(
    tr('Đã cập nhật xong'),
    tr('Convert Trend đã lên phiên bản {version}.').replace('{version}', current),
  );
}

/**
 * Open GitHub release page in the default web browser.
 */
export async function openReleasePage(customUrl?: string): Promise<void> {
  const url = customUrl || `https://github.com/${GITHUB_REPO}/releases/latest`;
  let parsed: URL;
  try {
    parsed = new URL(url);
  } catch {
    throw new Error(get(t)('Không thể kết nối đến máy chủ cập nhật.'));
  }
  if (parsed.protocol !== 'https:') {
    throw new Error(get(t)('Không thể kết nối đến máy chủ cập nhật.'));
  }
  if (isTauri) {
    const { openUrl } = await import('@tauri-apps/plugin-opener');
    await openUrl(url);
    return;
  }
  window.open(url, '_blank', 'noopener,noreferrer');
}
