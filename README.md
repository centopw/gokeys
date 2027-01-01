<p align="center"><img src="docs/images/banner.png" alt="goKeys, bộ gõ tiếng Việt cho Mac"></p>
<p align="center"><a href="https://github.com/centopw/gokeys/releases">Tải về</a> · <a href="https://github.com/centopw/gokeys/issues">Báo lỗi</a> · <a href="README.en.md">English</a></p>

goKeys gõ được Telex và VNI, viết lại từ OpenKey, miễn phí và mã nguồn mở. App đang ở bản beta, mình dùng hằng ngày trên máy mình.

![Cửa sổ cài đặt goKeys](docs/images/window.png)

## Có gì trong này

- Bấm <kbd>⌥</kbd> <kbd>Z</kbd> để chuyển Việt / Anh, thích phím khác thì đổi. Nhìn chữ **V** hay **E** trên thanh menu là biết đang ở chế độ nào.
- Nhớ ngôn ngữ của từng app: vào app chat thì gõ tiếng Việt, sang app code thì tự về tiếng Anh.
- Gõ tắt, ví dụ `vn` thành `Việt Nam`.
- Hỗ trợ Unicode, TCVN3 (ABC), VNI Windows, Unicode tổ hợp và CP1258, có sẵn công cụ chuyển mã cho mấy văn bản cũ.
- Đang gõ mà bị macOS hay app khác chặn thì goKeys báo ngay trên menu, kèm cách sửa.
- Không kết nối mạng. Mặc định goKeys không lưu gì bạn gõ. Nếu bạn bật **Ghi nhớ từ đã sửa**, goKeys chỉ nhớ từ bạn đổi lại và từ đứng ngay trước nó, lưu ngay trên máy bạn. Xem lại hay xoá lúc nào cũng được.

### Gõ thông minh (thử nghiệm)

Bật lên thì gõ được cả câu như `tôi quên password rồi` mà không phải chuyển Việt / Anh. goKeys tự đoán từng từ, đoán sai thì bấm <kbd>⌃</kbd> <kbd>⌥</kbd> <kbd>Z</kbd> để đổi lại từ vừa gõ.

Tính năng này mặc định tắt và chỉ chạy với bảng mã Unicode. Muốn thử thì bật **Gõ thông minh** ở trang **Bộ gõ**.

## Cài đặt

Cần macOS 12 trở lên, máy chip Apple hay Intel đều được. Windows và Linux chưa có bản cài.

Có [Homebrew](https://brew.sh) thì chạy:

```sh
brew install --cask centopw/tap/gokeys
```

Không thì tải **goKeys.dmg** ở trang [Releases](https://github.com/centopw/gokeys/releases), mở ra rồi kéo goKeys vào Applications.

Cài xong, mở goKeys lên:

1. macOS sẽ chặn ở lần mở đầu tiên vì goKeys chưa đăng ký với Apple. Vào **Cài đặt hệ thống → Quyền riêng tư & Bảo mật**, kéo xuống cuối rồi bấm **Vẫn mở**.
2. Làm theo hướng dẫn trên màn hình để bật goKeys trong mục **Trợ năng**. Chưa bật thì goKeys chưa gõ được trong các app khác.
3. Nhớ tắt bộ gõ cũ (OpenKey, EVKey, Unikey...), không thì chữ bị gõ đúp.

<details>
<summary>Homebrew báo lỗi khi cài?</summary>

- Báo tap chưa được tin cậy (trust): chạy `brew trust --cask centopw/tap/gokeys` rồi cài lại.
- Báo goKeys đã có sẵn trong Applications: thoát goKeys rồi chạy `brew install --cask --force centopw/tap/gokeys`. Cài đặt của bạn vẫn còn nguyên.

</details>

## Cập nhật

```sh
brew upgrade --cask gokeys
```

Homebrew sẽ tắt goKeys lúc cập nhật, nên xong nhớ mở lại thì mới gõ tiếp được. Nếu cài bằng file .dmg thì thoát goKeys, tải bản mới rồi chép đè lên. macOS có thể lại bắt bấm **Vẫn mở** như lần đầu.

Mỗi bản có gì mới thì xem ở [CHANGELOG](CHANGELOG.md).

**Đang dùng bản 0.2.0 hoặc cũ hơn?** Lần này bạn phải cấp quyền lại: vào mục **Trợ năng**, chọn goKeys, bấm **–** để xoá rồi thêm lại. Nếu thấy goKeys trong mục **Giám sát đầu vào** thì xoá luôn, không cần thêm lại. Từ 0.3.0 trở đi cập nhật không bị mất quyền nữa.

## Không gõ được?

| Bạn thấy | Thử cách này |
|---|---|
| Thanh menu hiện chữ **E** | Đang ở chế độ tiếng Anh, bấm <kbd>⌥</kbd> <kbd>Z</kbd> để chuyển. |
| goKeys báo thiếu quyền dù đã bật | Xoá goKeys khỏi mục **Trợ năng** rồi thêm lại. Có goKeys trong **Giám sát đầu vào** thì xoá luôn. |
| Chỉ ô mật khẩu là không gõ được | Không phải lỗi. macOS không cho app nào đọc phím ở ô mật khẩu, ra chỗ khác là gõ lại bình thường. |
| Chữ bị gõ đúp | Còn bộ gõ khác đang chạy, tắt nó đi. |

Vẫn không được thì [báo lỗi cho mình](https://github.com/centopw/gokeys/issues), nhớ kèm kết quả của lệnh này. Trong đó chỉ có cài đặt và vài con số thống kê, không có nội dung bạn gõ.

```sh
/Applications/goKeys.app/Contents/MacOS/gokeysd status
```

## Gỡ cài đặt

```sh
brew uninstall --cask gokeys
```

Thêm `--zap` nếu muốn xoá luôn cài đặt.

Nếu cài bằng file .dmg thì tắt **Khởi động cùng máy** trong goKeys, thoát app rồi kéo vào Thùng rác. Cài đặt nằm ở `~/Library/Application Support/gokeys`, không cần nữa thì xoá nốt.

## Dành cho lập trình viên

Cách build và cấu trúc code nằm trong [README tiếng Anh](README.en.md#build-it-yourself).

goKeys dùng giấy phép [GNU GPL 3.0](LICENSE). Phần xử lý gõ tiếng Việt được viết lại từ [OpenKey](https://github.com/tuyenvm/OpenKey) (© 2019 Tuyen Mai, cũng GPL 3.0).
