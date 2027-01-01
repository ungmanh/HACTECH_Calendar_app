# HACTECH Calendar (Windows)

Ứng dụng Windows nhỏ gọn (~7 MB) viết bằng **Rust thuần** (`eframe`/`egui`), giúp đồng bộ lịch học từ [sinhvien.hactech.edu.vn](https://sinhvien.hactech.edu.vn/students/schedule) trực tiếp vào **iCloud Calendar** (Lịch mặc định của iPhone).

## Tính năng
- Tự động đăng nhập cổng sinh viên HACTECH và tải toàn bộ lịch học.
- Chuyển đổi chuẩn múi giờ `UTC → Asia/Ho_Chi_Minh (UTC+7)`.
- Đồng bộ iCloud CalDAV thông minh: tự tìm/tạo lịch `Lịch học HACTECH` và cập nhật theo `UID` (không tạo trùng lặp, xử lý sạch lỗi `HTTP 412`).
- Xuất dự phòng file `hactech_schedule.ics` cạnh file `.exe`.
- Giao diện tối giản dùng font **Google Sans Flex** (nhúng sẵn, hỗ trợ đầy đủ tiếng Việt), hỗ trợ **Light / Dark mode**.
- Cửa sổ hướng dẫn tạo **App-Specific Password** kèm hình minh hoạ ngay trong app (bấm nút **`?`**).
- Gói gọn trong 1 file `.exe` duy nhất (không cần Python, không cần WebView2).

## Cách sử dụng
1. Tải file `hactech-calendar.exe` (hoặc tự build theo hướng dẫn bên dưới) và mở lên.
2. Điền 4 ô thông tin:
   - Tên đăng nhập cổng sinh viên (mã sinh viên)
   - Mật khẩu cổng sinh viên
   - Tên đăng nhập iCloud (email Apple ID)
   - Mật khẩu ứng dụng (**App-Specific Password** tạo tại [account.apple.com](https://account.apple.com) — bấm nút `?` cạnh ô nhập để xem hướng dẫn có hình minh hoạ)
3. Bấm **Đồng bộ**. App sẽ tự lưu thông tin vào `config.json` cục bộ trên máy bạn (cạnh file `.exe`) cho các lần mở sau.

## Tự build từ mã nguồn
Yêu cầu Rust (`rustup`) và Visual Studio C++ Build Tools trên Windows:

```powershell
cargo test
cargo build --release
```

File thực thi sau khi build nằm tại `target\release\hactech-calendar.exe`.

## Lưu ý bảo mật
- Không chia sẻ file `config.json`, `*.env`, hay `*.ics` (đã được chặn trong `.gitignore`).
- Chỉ dùng **App-Specific Password** của Apple, không dùng mật khẩu Apple ID chính.
