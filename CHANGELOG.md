# Các thay đổi

Mỗi mục là nội dung trang phát hành của phiên bản đó trên GitHub.

## 0.3.0

**Đang dùng bản 0.2.0 trở về trước?** Cần cấp quyền lại một lần: vào **Cài đặt hệ thống → Quyền riêng tư & Bảo mật → Trợ năng**, xoá goKeys bằng nút **–** rồi thêm lại. Nếu goKeys còn nằm trong mục **Giám sát đầu vào** thì xoá ở đó và không cần thêm lại. Từ bản này, các lần cập nhật sau giữ nguyên quyền.

### Mới
- **Cửa sổ cài đặt được thiết kế lại**, có sáu trang: Bộ gõ, Gõ tắt, Ứng dụng, Phím tắt, Chuyển mã và Hệ thống. Bảng trên thanh menu cũng theo giao diện này.
- **Cài bằng Homebrew:** `brew install --cask centopw/tap/gokeys`.
- **Hướng dẫn lần đầu rõ hơn:** chỉ từng bước cấp quyền, kèm một bảng nhỏ bên cạnh Cài đặt hệ thống để kéo goKeys vào danh sách.
- **Trang Ủng hộ goKeys**, có mã VietQR.

### Thay đổi
- **Chỉ cần một quyền thay vì hai:** Trợ năng.
- **Mục cũ trong Giám sát đầu vào không còn âm thầm chặn việc gõ.** goKeys báo có mục cũ, chỉ cách xoá và tự khởi động lại sau khi xoá.
- **Các bản phát hành dùng chung một chứng chỉ ký**, nên macOS nhận ra bản cập nhật.
- **Gõ thông minh (thử nghiệm)** có cách đọc riêng cho VNI, nên từ tiếng Anh gõ bằng VNI được giữ nguyên. Khi không chắc chữ nào đang có trên màn hình, ví dụ ngay sau một từ gõ tắt, tính năng này để yên từ đó.
- goKeys chuyển sang giấy phép GNU GPL 3.0 và ghi công OpenKey.

### Đã sửa
- Lựa chọn phát âm thanh khi chuyển Việt / Anh trong cửa sổ cài đặt nay được lưu.
- Cửa sổ cài đặt giữ nguyên trang đang mở, không tự quay về trang đầu.
- Ô gõ thử luôn ra tiếng Việt, kể cả khi đang ở chế độ tiếng Anh, và chữ dài không bị che.
- Phím tắt chuyển Việt / Anh không còn hiện thừa chữ **B**.
- Kéo goKeys từ bảng cấp quyền không còn làm cửa sổ chính nhảy lên trước.
- Bảng trên thanh menu mở đúng chiều cao và không còn nút của cửa sổ.

### Lỗi đã biết
- macOS yêu cầu bấm **Vẫn mở** với bản mới tải về, vì goKeys chưa đăng ký với Apple.
- Nếu ẩn goKeys bằng ⌘H khi đang cấp quyền, bảng nhỏ không còn đi theo Cài đặt hệ thống cho đến khi mở lại hướng dẫn.

## 0.2.0

### Mới
- **Hướng dẫn ngắn khi mở lần đầu:** kiểu gõ, thói quen, quyền truy cập, sẵn sàng.
- **Bảng cấp quyền** hiện trên Cài đặt hệ thống: kéo goKeys vào danh sách, cấp quyền xong sẽ tự quay lại.
- **Gõ thông minh (thử nghiệm, tắt sẵn):** tự nhận biết từng từ là tiếng Việt hay tiếng Anh. Nhấn <kbd>⌃</kbd> <kbd>⌥</kbd> <kbd>Z</kbd> để đổi lại từ vừa gõ. Chỉ dùng với bảng mã Unicode.
- Dùng được với bố cục bàn phím Latin của ngôn ngữ khác và kiểu nhập Romaji.

### Đã sửa
- Giữ đúng dấu ngoặc quanh từ: `[tooi` ra `[tôi`. Gõ tắt dùng được sau dấu ngoặc.
- Từ kéo dài vẫn giữ dấu (`dungsss`).
- Dùng phím xoá để quay lại sửa một từ không còn làm mất chữ hoặc lặp chữ.

## 0.1.0

Bản thử nghiệm đầu tiên, cho macOS 12 trở lên, chip Apple và Intel.

- Gõ tiếng Việt kiểu Telex và VNI trong ứng dụng bất kỳ, đổi Việt / Anh bằng một phím tắt.
- Nhớ ngôn ngữ theo từng ứng dụng.
- Gõ tắt.
- Gõ và chuyển mã Unicode, TCVN3 (ABC), VNI Windows, Unicode tổ hợp và CP1258.
- Menu cho biết lý do khi macOS hoặc ứng dụng khác chặn việc gõ.
- Không kết nối mạng, không lưu những gì bạn gõ.
