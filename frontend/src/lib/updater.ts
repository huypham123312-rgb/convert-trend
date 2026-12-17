import { writable, get } from 'svelte/store';
import { clean, coerce, compare, valid } from 'semver';
import { isTauri } from './tauri-bridge';
import { t } from './i18n';

interface GitHubReleaseAsset {
  name?: string;
  browser_download_url?: string;
}

export interface UpdateInfo {
  status: 'idle' | 'checking' | 'up-to-date' | 'available' | 'downloading' | 'downloaded' | 'error';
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
const APP_VERSION = '0.1.1';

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

let checkInFlight: Promise<void> | null = null;

export function checkForUpdates(manual = false): Promise<void> {
  if (checkInFlight) return checkInFlight;
  if (get(updateStore).status === 'downloading') return Promise.resolve();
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
 * Ask the public repo's GitHub Releases API for the latest version. This is the
 * only network request the app makes; it sends nothing about the user. There is
 * no silent install: an unsigned build can't be verified by a self-updater, so
 * the user downloads the installer in their browser.
 */
async function performUpdateCheck(manual: boolean = false): Promise<void> {
  updateStore.update((s) => ({
    ...s,
    status: 'checking',
    error: null,
  }));

  try {
    if (isTauri) {
      const { getVersion } = await import('@tauri-apps/api/app');
      const currentVersion = await getVersion();
      updateStore.update(s => ({ ...s, currentVersion }));
    }

    const res = await fetch(`https://api.github.com/repos/${GITHUB_REPO}/releases/latest`, {
      signal: AbortSignal.timeout(15000),
      headers: {
        Accept: 'application/vnd.github.v3+json',
      },
    });

    if (res.status === 404) {
      // No releases published yet on GitHub repo
      updateStore.update((s) => ({
        ...s,
        status: 'up-to-date',
        latestVersion: s.currentVersion,
        error: null,
      }));
      return;
    }

    if (!res.ok) {
      throw new Error(`GitHub API HTTP ${res.status}: ${res.statusText}`);
    }

    const data = await res.json();
    const tag = (data.tag_name || '').replace(/^v/, '');
    const notes = data.body || '';
    const pubDate = data.published_at || '';

    // Find Windows installer asset (.exe)
    const exeAsset = Array.isArray(data.assets)
      ? data.assets.find((a: GitHubReleaseAsset) => a.name?.endsWith('.exe'))
      : null;
    // Only ever send the user to this repo's own downloads.
    const candidate = exeAsset ? exeAsset.browser_download_url : data.html_url;
    const downloadUrl = typeof candidate === 'string' && candidate.startsWith(`https://github.com/${GITHUB_REPO}/`)
      ? candidate
      : null;

    const currentVersion = get(updateStore).currentVersion;
    if (tag && compareVersions(tag, currentVersion) > 0) {
      updateStore.set({
        status: 'available',
        currentVersion,
        latestVersion: tag,
        version: tag,
        releaseNotes: notes,
        publishedAt: pubDate,
        downloadProgress: 0,
        bytesDownloaded: 0,
        totalBytes: 0,
        error: null,
        directDownloadUrl: downloadUrl,
      });
    } else {
      updateStore.update((s) => ({
        ...s,
        status: 'up-to-date',
        latestVersion: tag || s.currentVersion,
        version: null,
        error: null,
      }));
    }
  } catch (err: unknown) {
    console.error('[Updater] Check failed:', err);
    const errMsg = err instanceof Error && err.message ? err.message : get(t)('Không thể kết nối đến máy chủ cập nhật.');
    updateStore.update((s) => ({
      ...s,
      status: manual ? 'error' : 'idle',
      error: manual ? errMsg : null,
    }));
  }
}

/**
 * Opens the new installer (or the release page) in the browser.
 */
export async function installUpdate(): Promise<void> {
  try {
    await openReleasePage(get(updateStore).directDownloadUrl ?? undefined);
  } catch (err: unknown) {
    updateStore.update(s => ({
      ...s,
      status: 'error',
      error: err instanceof Error ? err.message : String(err),
    }));
  }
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
