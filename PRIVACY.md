# Quyền riêng tư và những gì app làm trên máy bạn

Convert Trend **không thu thập dữ liệu, không có tài khoản, không gửi tệp hay thông tin nào ra mạng.** Kết nối duy nhất app tự mở là hỏi GitHub xem có bản mới không (xem mục Mạng). Dưới đây là từng thứ app chạm vào, kèm chỗ trong mã nguồn để bạn tự kiểm tra.

## Theo dõi phím giữ khi kéo và chuột

- **Để làm gì:** nhận ra lúc bạn giữ phím đã chọn (mặc định Shift, đổi được sang Ctrl hoặc Alt) trong khi kéo tệp, để hiện vòng tròn định dạng.
- **Cách làm:** hook bàn phím và chuột cấp thấp của Windows (`SetWindowsHookExW`, `WH_KEYBOARD_LL`, `WH_MOUSE_LL`).
- **Chỉ xét:** phím đã chọn (Shift / Ctrl / Alt), phím Esc, nút chuột trái/phải. Vị trí chuột chỉ được đọc khi đang kéo với phím đó.
- **Không:** ghi lại phím bạn gõ, lưu ra tệp, hay gửi đi đâu. Các phím khác đi thẳng qua, app không đọc.
- **Code:** [`crates/app/src/drag_detector.rs`](crates/app/src/drag_detector.rs) — hàm `keyboard_hook`, `mouse_hook`.

## Tệp của bạn

- App chỉ đọc tệp bạn kéo vào vòng tròn.
- Tệp mới ghi cạnh tệp gốc (hoặc vào thư mục bạn chọn trong Cài đặt). **Tệp gốc không bị sửa, ghi đè hay xoá.**
- Đổi định dạng diễn ra hoàn toàn trên máy. Với video/âm thanh, app gọi FFmpeg đi kèm bộ cài (thư mục `bin` cạnh app). Với PDF, app đọc bằng PDFium đi kèm (`bin\pdfium.dll`), ngay trong app, không gửi đi đâu. Với tài liệu Office, app gọi LibreOffice **đã cài trên máy bạn**, với một thư mục cấu hình tạm riêng và không dùng máy in. Các tiến trình đó chạy trong một Job object của Windows, nên app chỉ tắt đúng tiến trình nó đã mở ([`external.rs`](crates/core/src/converters/external.rs)).
- **Code:** [`crates/core/src/`](crates/core/src/) (bộ chuyển đổi), [`crates/core/src/path_utils.rs`](crates/core/src/path_utils.rs) (chọn tên tệp ra, không ghi đè).

## Mạng

- Phần Rust của app không có thư viện mạng nào (xem [`Cargo.toml`](Cargo.toml)).
- Cửa sổ giao diện bị chặn mọi kết nối ra ngoài bằng chính sách CSP ở [`crates/app/tauri.conf.json`](crates/app/tauri.conf.json). `connect-src` chỉ mở thêm đúng một địa chỉ: `https://api.github.com`.
- **Kiểm tra bản mới:** khoảng 10 giây sau khi mở app, và khi bạn bấm «Kiểm tra cập nhật», app hỏi `api.github.com/repos/huypham123312-rgb/convert-trend/releases/latest` xem số phiên bản mới nhất. Yêu cầu không kèm tệp, cài đặt hay mã máy nào của bạn; như mọi trang web, GitHub vẫn thấy địa chỉ IP. Code: [`frontend/src/lib/updater.ts`](frontend/src/lib/updater.ts).
- App **không tự tải hay tự cài** bản mới. Có bản mới thì nút «Tải bản mới» mở trình duyệt tới trang tải của chính repo này; bạn tự chạy bộ cài.
- Các nút GitHub / Website trong Cài đặt chỉ mở trình duyệt khi bạn bấm.

## Lưu trên máy

- Cài đặt (ngôn ngữ, giao diện, tuỳ chọn chuyển đổi): trong thư mục dữ liệu của app, `%LOCALAPPDATA%\com.converttrend.app`.
- Nếu bật **Khởi động cùng Windows**: app thêm một mục vào `HKEY_CURRENT_USER\...\Run`. Tắt tuỳ chọn là mục đó bị gỡ.
- App không ghi nhật ký ra tệp.

## Gỡ app

Gỡ qua Cài đặt Windows như mọi app khác. Muốn xoá sạch cài đặt: xoá thư mục `%LOCALAPPDATA%\com.converttrend.app`.

## Thấy điều gì không khớp?

Mở [Issue](../../issues) trên repo này. Nếu code làm khác những gì ghi ở đây thì đó là lỗi, và tài liệu hoặc code sẽ được sửa.
