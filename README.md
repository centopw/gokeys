<p align="center"><img src="apps/settings/icons/icon_128x128.png" width="96" alt=""></p>
<h1 align="center">goKeys</h1>
<p align="center">Bộ gõ tiếng Việt cho máy Mac.</p>
<p align="center"><a href="README.en.md">English</a> · <a href="https://github.com/centopw/gokeys/releases">Tải về</a> · <a href="https://github.com/centopw/gokeys/issues">Báo lỗi</a></p>

Bàn phím không có sẵn chữ `ế` hay `ư`. goKeys ghép các phím bạn gõ thành chữ tiếng Việt:

| Bạn gõ | Kết quả | Kiểu gõ |
|---|---|---|
| `tieengs Vieetj` | tiếng Việt | Telex |
| `tie61ng Vie65t` | tiếng Việt | VNI |

![Cửa sổ cài đặt goKeys](docs/images/window.png)

## Tính năng

- **Đổi Việt / Anh bằng một phím tắt.** Nhấn <kbd>⌥</kbd> <kbd>Z</kbd>. Thanh menu hiện **V** hoặc **E**.
- **Nhớ theo từng ứng dụng.** Chat thì gõ tiếng Việt, viết code thì gõ tiếng Anh, không cần đổi tay.
- **Gõ tắt.** Gõ `vn` ra `Việt Nam`.
- **Gõ thử trước.** Cửa sổ cài đặt có ô gõ thử, dùng được ngay cả khi chưa cấp quyền.
- **Nhiều bảng mã.** Gõ và chuyển mã Unicode, TCVN3 (ABC), VNI Windows, Unicode tổ hợp và CP1258.
- **Báo rõ khi có lỗi.** Khi macOS chặn goKeys hoặc ứng dụng khác khoá bàn phím, menu cho biết lý do và cách xử lý.
- **Riêng tư.** goKeys không kết nối mạng và không lưu những gì bạn gõ.

## Dùng được chưa?

| Hệ điều hành | Tình trạng |
|---|---|
| macOS 12 trở lên, chip Apple và Intel | **Bản thử nghiệm (beta).** Tác giả dùng hằng ngày. |
| Windows, Linux | Chưa dùng được. Đã có mã nguồn nhưng chưa có bản cài đặt. |

**Gõ thông minh (thử nghiệm).** Tự nhận biết từng từ, nên gõ được `tôi quên password rồi` mà không cần đổi qua lại. Tính năng này tắt sẵn; bật **Gõ thông minh** ở trang **Bộ gõ** trong cửa sổ cài đặt. Từ nào sai thì nhấn <kbd>⌃</kbd> <kbd>⌥</kbd> <kbd>Z</kbd> để đổi lại. Chỉ dùng với bảng mã Unicode.

## Cài đặt trên Mac

Dùng [Homebrew](https://brew.sh):

```sh
brew install --cask centopw/tap/gokeys
```

Nếu Homebrew báo tap chưa được tin cậy, chạy `brew trust --cask centopw/tap/gokeys` rồi thử lại. Nếu đã cài goKeys bằng tay, thoát ứng dụng rồi thêm `--force` để Homebrew quản lý bản đó; cài đặt của bạn vẫn giữ nguyên. Sau đó mở goKeys và làm tiếp từ bước 3.

Hoặc cài bằng tay:

1. Tải **goKeys.dmg** ở trang [Releases](https://github.com/centopw/gokeys/releases) rồi mở ra.
2. Kéo **goKeys** vào **Applications**.
3. Mở goKeys. Lần đầu macOS sẽ không cho mở vì bản thử nghiệm chưa đăng ký với Apple. Vào **Cài đặt hệ thống → Quyền riêng tư & Bảo mật**, kéo xuống dưới và bấm **Vẫn mở**.
4. Làm theo hướng dẫn trong cửa sổ. goKeys cần một quyền để đọc và gõ phím: bật **goKeys** trong mục **Trợ năng**.
5. Thoát các bộ gõ tiếng Việt khác để chữ không bị gõ hai lần.

Thanh menu hiện chữ **V** là gõ được.

**Cập nhật:** chạy `brew upgrade --cask gokeys` rồi mở lại goKeys; chưa mở lại thì chưa gõ được. Nếu không dùng Homebrew, thoát goKeys, tải **goKeys.dmg** mới và thay ứng dụng cũ. [Các thay đổi](CHANGELOG.md).

**Khi cập nhật từ bản 0.2.0 trở về trước** cần cấp quyền lại một lần: xoá goKeys khỏi danh sách **Trợ năng** bằng nút **–** rồi thêm lại. Nếu goKeys còn nằm trong mục **Giám sát đầu vào** thì xoá ở đó và không cần thêm lại: goKeys không dùng quyền này nữa, và mục cũ sẽ chặn việc gõ. Từ bản 0.3.0, các lần cập nhật sau giữ nguyên quyền. macOS vẫn có thể yêu cầu bấm **Vẫn mở** (bước 3) với mỗi bản mới tải về, vì goKeys chưa đăng ký với Apple.

**Gỡ cài đặt:** với Homebrew, chạy `brew uninstall --cask gokeys`; thêm `--zap` để xoá cả cài đặt. Nếu không dùng Homebrew, tắt **Khởi động cùng máy** trong cửa sổ cài đặt, thoát goKeys trên thanh menu rồi kéo ứng dụng vào Thùng rác. Cài đặt vẫn nằm trong `~/Library/Application Support/gokeys`; muốn xoá hết thì xoá cả thư mục này.

## Khi không gõ được

| Hiện tượng | Cách xử lý |
|---|---|
| Thanh menu hiện chữ **E** | Nhấn <kbd>⌥</kbd> <kbd>Z</kbd>. |
| Menu báo thiếu quyền | Làm lại bước 4. Nếu quyền đã bật sẵn, xoá goKeys khỏi danh sách rồi thêm lại. Nếu goKeys có trong **Giám sát đầu vào** thì xoá luôn ở đó. |
| Không gõ được ở một chỗ, ví dụ ô mật khẩu | Bình thường. macOS không cho ứng dụng nào đọc phím ở đó. Rời khỏi ô đó là gõ lại được. |
| Chữ bị gõ hai lần | Có bộ gõ khác đang chạy. Hãy thoát bộ gõ đó. |

Vẫn chưa được? [Tạo báo lỗi](https://github.com/centopw/gokeys/issues) và dán kết quả của lệnh dưới đây. Lệnh này chỉ hiện cài đặt và số đếm, không hiện nội dung bạn gõ:

```sh
/Applications/goKeys.app/Contents/MacOS/gokeysd status
```

Hướng dẫn tự build có trong [README tiếng Anh](README.en.md#build-it-yourself).

## Giấy phép

goKeys là phần mềm tự do theo giấy phép [GNU GPL 3.0](LICENSE). Bộ xử lý gõ được chuyển từ [OpenKey](https://github.com/tuyenvm/OpenKey), © 2019 Tuyen Mai, cũng theo GPL 3.0.
