# Convert Trend

Đổi định dạng ảnh, video, âm thanh, tài liệu ngay trên máy Windows. **Miễn phí, chạy offline, không tải tệp lên đâu cả.**

Giữ **Shift** rồi kéo một tệp trong Explorer → vòng tròn định dạng hiện ra → thả tệp vào định dạng muốn đổi. Tệp mới nằm cạnh tệp gốc; tệp gốc không bị sửa.

> Trạng thái: đang phát triển, **chưa có bản cài chính thức**. Bản cài sẽ đăng ở mục [Releases](../../releases).

## Vì sao mã nguồn công khai

App này cần quyền theo dõi phím giữ khi kéo (Shift / Ctrl / Alt) và thao tác kéo chuột trên toàn Windows. Quyền đó cũng là thứ phần mềm độc hại hay dùng, nên toàn bộ mã nguồn để công khai ở đây để ai cũng tự kiểm tra được app làm gì và không làm gì.

- App làm gì với máy bạn, nằm ở đâu trong code: [PRIVACY.md](PRIVACY.md).
- Tự build từ mã nguồn này: xem mục [Tự build](#tự-build).

## Cách dùng

1. Mở app: cửa sổ Cài đặt hiện ra kèm hướng dẫn; chọn **Tiếng Việt** hoặc **English** ở tab Chung.
2. Đóng cửa sổ, app nằm ở khay hệ thống (góc phải thanh tác vụ, có thể nằm trong nút **^**).
3. Giữ **Shift** và kéo tệp → thả vào định dạng muốn đổi. Kéo nhiều tệp một lúc để đổi hàng loạt. Muốn dùng **Ctrl** hoặc **Alt** thay Shift: Cài đặt → Phím tắt.
4. Nhả phím hoặc bấm **Esc** để huỷ.

Một số định dạng cần công cụ có sẵn trên máy: video/âm thanh dùng FFmpeg, tài liệu Office dùng LibreOffice. Thiếu công cụ thì app báo, không tự tải gì về.

## Tự build

Cần: Windows 10/11, [Rust](https://rustup.rs) (stable, MSVC), Node 24, [pnpm](https://pnpm.io).

```powershell
cd frontend
pnpm install --frozen-lockfile
pnpm test
cd ..
.\frontend\node_modules\.bin\tauri build --no-bundle
# → target\release\convert-trend.exe
```

## Nguồn gốc và giấy phép

- Phần lõi dựa trên [Vertex](https://github.com/rainaku/Vertex) của rainaku (Apache-2.0), đã đổi tên, gỡ phần tự cập nhật trỏ về Vertex và chỉnh lại. Chi tiết: [NOTICE](NOTICE).
- Giấy phép: [Apache-2.0](LICENSE).
- Website: [trendiora.com](https://trendiora.com)

---

**English.** Convert Trend is a free, offline file converter for Windows: hold Shift, drag a file, drop it on a format. The source is public so anyone can verify what the app does with the system-wide Shift/drag hooks it needs; see [PRIVACY.md](PRIVACY.md). Based on [Vertex](https://github.com/rainaku/Vertex) (Apache-2.0).
