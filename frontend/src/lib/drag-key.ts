import { invoke } from '@tauri-apps/api/core';
import { get, writable } from 'svelte/store';

export type DragKey = 'shift' | 'ctrl' | 'alt';
export const DRAG_KEYS: DragKey[] = ['shift', 'ctrl', 'alt'];
export const DRAG_KEY_LABELS: Record<DragKey, string> = { shift: 'Shift', ctrl: 'Ctrl', alt: 'Alt' };
export const DRAG_KEY_STORAGE = 'convert-trend.drag-key.v1';

function initialDragKey(): DragKey {
  try {
    const saved = localStorage.getItem(DRAG_KEY_STORAGE);
    if (saved && (DRAG_KEYS as string[]).includes(saved)) return saved as DragKey;
  } catch {}
  return 'shift';
}

export const dragKey = writable<DragKey>(initialDragKey());

/** The native hook starts on Shift; tell it the saved choice on every launch. */
export async function syncNativeDragKey(key: DragKey): Promise<void> {
  if ('__TAURI_INTERNALS__' in window) {
    await invoke('set_drag_modifier', { key });
  }
}

export async function setDragKey(key: DragKey): Promise<void> {
  const previous = get(dragKey);
  await syncNativeDragKey(key);
  try {
    localStorage.setItem(DRAG_KEY_STORAGE, key);
  } catch (error) {
    try { await syncNativeDragKey(previous); } catch {}
    throw error;
  }
  dragKey.set(key);
}
