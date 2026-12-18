# Convert Trend

Đổi định dạng ảnh, video, âm thanh, tài liệu ngay trên máy Windows. **Miễn phí, chạy offline, không tải tệp lên đâu cả.**

Giữ **Shift** rồi kéo một tệp trong Explorer → vòng tròn định dạng hiện ra → thả tệp vào định dạng muốn đổi. Tệp mới nằm cạnh tệp gốc; tệp gốc không bị sửa.

> Tải bản cài ở mục [Releases](../../releases). Windows 10/11 64-bit.

## Vì sao mã nguồn công khai

App này cần quyền theo dõi phím giữ khi kéo (Shift / Ctrl / Alt) và thao tác kéo chuột trên toàn Windows. Quyền đó cũng là thứ phần mềm độc hại hay dùng, nên toàn bộ mã nguồn để công khai ở đây để ai cũng tự kiểm tra được app làm gì và không làm gì.

- App làm gì với máy bạn, nằm ở đâu trong code: [PRIVACY.md](PRIVACY.md).
- Tự build từ mã nguồn này: xem mục [Tự build](#tự-build).

## Cách dùng

1. Mở app: cửa sổ Cài đặt hiện ra kèm hướng dẫn; chọn **Tiếng Việt** hoặc **English** ở tab Chung.
2. Đóng cửa sổ, app nằm ở khay hệ thống (góc phải thanh tác vụ, có thể nằm trong nút **^**).
3. Giữ **Shift** và kéo tệp → thả vào định dạng muốn đổi. Kéo nhiều tệp một lúc để đổi hàng loạt. Muốn dùng **Ctrl** hoặc **Alt** thay Shift: Cài đặt → Phím tắt.
4. Nhả phím hoặc bấm **Esc** để huỷ.

- **Video, âm thanh:** dùng FFmpeg (bản LGPL) **gói sẵn trong bộ cài**, không cần cài thêm.
- **PDF:** sang ảnh (mỗi trang một ảnh; nhiều trang thì nằm trong thư mục cùng tên), sang TXT, sang Word. PDF → Word giữ phông, cỡ, màu, đậm/nghiêng, căn lề, khổ giấy, hình và bảng có kẻ ô (cả ô gộp, ô tô nền); trang dạng thiết kế (slide, poster) giữ nguyên hình nền và đặt chữ sửa được đúng chỗ; bảng không kẻ có thể lệch. PDF scan (chỉ có ảnh) thì đổi sang ảnh. Dùng PDFium gói sẵn.
- **Tài liệu Office (Word, Excel, PowerPoint):** cần [LibreOffice](https://www.libreoffice.org/download/) cài trên máy. Chưa có thì app báo, không tự tải gì về.

## Tự build

Cần: Windows 10/11, [Rust](https://rustup.rs) (stable, MSVC), Node 24, [pnpm](https://pnpm.io).

```powershell
.\scripts\Fetch-FFmpeg.ps1   # tải FFmpeg LGPL cố định, kiểm SHA-256 → engines\ffmpeg\
.\scripts\Fetch-Pdfium.ps1   # tải PDFium cố định, kiểm SHA-256 → engines\pdfium\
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
- PDFium gói kèm: bản build của [bblanchon/pdfium-binaries](https://github.com/bblanchon/pdfium-binaries) (BSD-3-Clause / Apache-2.0); giấy phép trong `bin\PDFIUM-LICENSE.txt` và `bin\pdfium-licenses\`. Phiên bản và SHA-256: [`scripts/Fetch-Pdfium.ps1`](scripts/Fetch-Pdfium.ps1).
- FFmpeg gói kèm: bản build LGPL của [BtbN/FFmpeg-Builds](https://github.com/BtbN/FFmpeg-Builds), không sửa, nạp dưới dạng DLL riêng; giấy phép và nguồn ghi trong `bin\FFMPEG-LICENSE.txt`, `bin\FFMPEG-README.txt` của thư mục cài. Phiên bản và SHA-256: [`scripts/Fetch-FFmpeg.ps1`](scripts/Fetch-FFmpeg.ps1).
- Website: [trendiora.com](https://trendiora.com)

---

**English.** Convert Trend is a free, offline file converter for Windows: hold Shift, drag a file, drop it on a format. The source is public so anyone can verify what the app does with the system-wide Shift/drag hooks it needs; see [PRIVACY.md](PRIVACY.md). Based on [Vertex](https://github.com/rainaku/Vertex) (Apache-2.0).
