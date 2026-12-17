export const settingLabels = {
  language: { vi: 'Ngôn ngữ giao diện', en: 'Display Language', aliases: 'ngôn ngữ language tiếng việt english' },
  theme: { vi: 'Chủ đề giao diện', en: 'Appearance', aliases: 'giao diện chủ đề sáng tối theme light dark mode màu sắc' },
  sound: { vi: 'Hiệu ứng âm thanh', en: 'Sound Effects', aliases: 'âm thanh hiệu ứng sound effects sfx tiếng động mute' },
  profiles: { vi: 'Hồ sơ chuyển đổi', en: 'Optimized profiles', aliases: 'hồ sơ profile balanced web quality preset' },
  quality: { vi: 'Chất lượng JPG / AVIF', en: 'JPG / AVIF quality', aliases: 'chất lượng quality jpg avif nén' },
  folder: { vi: 'Thư mục xuất file', en: 'Output folder', aliases: 'thư mục folder output đầu ra đích' },
  collision: { vi: 'Quy tắc trùng tên tệp', en: 'Collision policy', aliases: 'trùng tên tệp collision ghi đè overwrite' },
  metadata: { vi: 'Xóa siêu dữ liệu (EXIF / GPS)', en: 'Strip metadata (EXIF / GPS)', aliases: 'exif siêu dữ liệu metadata gps riêng tư' },
  background: { vi: 'Màu nền mặc định cho JPG', en: 'JPG background fill color', aliases: 'màu nền background color' },
  dimensions: { vi: 'Chiều rộng / Chiều cao tối đa', en: 'Maximum width & height', aliases: 'kích thước rộng cao width height dimension video' },
  codec: { vi: 'Bộ mã hóa video', en: 'Video codec', aliases: 'video codec h264 h265 mã hóa' },
  crf: { vi: 'Chất lượng video (CRF)', en: 'Constant Rate Factor (CRF)', aliases: 'crf nét dung lượng video' },
  avif: { vi: 'Tốc độ mã hóa AVIF', en: 'AVIF encoding speed', aliases: 'avif tốc độ speed' },
  gif: { vi: 'Ngưỡng trong suốt alpha GIF', en: 'GIF alpha threshold', aliases: 'gif alpha trong suốt threshold' },
  dpi: { vi: 'Độ phân giải PDF / SVG (DPI)', en: 'PDF / SVG render DPI', aliases: 'dpi pdf svg tài liệu phân giải' },
  audio: { vi: 'Âm thanh video (kbps)', en: 'Video audio bitrate (kbps)', aliases: 'âm thanh audio bitrate kbps video' },
  preset: { vi: 'Tốc độ CPU encode (Preset)', en: 'Encoding speed preset', aliases: 'preset cpu fast medium slow tốc độ encode video' },
};

export type SettingId = keyof typeof settingLabels;

function normalizeSearch(text: string): string {
  return text.toLowerCase().normalize('NFD').replace(/\p{M}/gu, '').replace(/đ/g, 'd');
}

export function searchWords(query: string): string[] {
  return normalizeSearch(query).match(/[\p{L}\p{N}]+/gu) ?? [];
}

export function matchesSearch(words: string[], ...labels: string[]): boolean {
  const text = normalizeSearch(labels.join(' '));
  return words.length > 0 && words.every(word => text.includes(word));
}
