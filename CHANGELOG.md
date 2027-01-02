# Có gì mới

Phần của mỗi phiên bản cũng là nội dung trang phát hành trên GitHub.

## Sắp tới

### Đã sửa
- Bật Gõ thông minh thì gõ được ngoặc vuông và ngoặc nhọn bình thường: `- [ ] việc cần làm`, `[]`, `{}`, `[1, 2]`, `["a"]`, `{ name }` không còn thành `ơ ư`. Gõ `ơ thế ư` bằng `[` và `]` vẫn như cũ.
- Chữ trong ngoặc ra đúng dấu: `[ảnh]`, `[ở đâu]`, `[nhà của]`. Ngoặc đứng sau `!`, `(`, `#` cũng vậy: `![ảnh](a.png)`, `([tôi])`.
- `{ 1` không còn bị thừa một dấu ngoặc.
- `không hiểu how` giữ nguyên `how` ở cuối câu. `cây sú`, `rừng sú` ra đúng chữ `sú`.

## 0.3.3

### Mới
- **Ghi nhớ từ đã sửa**: goKeys đoán sai mà bạn đổi lại thì lần sau goKeys gõ đúng từ đó, tắt máy mở lại vẫn nhớ. Đổi lại bằng <kbd>⌃</kbd> <kbd>⌥</kbd> <kbd>Z</kbd>, gõ đúp phím cuối (`carr` ra `car`), hoặc xóa đi gõ lại hai lần.
  - Mặc định tắt. Bật ở trang **Bộ gõ**, cần bật **Gõ thông minh** trước.
  - goKeys chỉ lưu từ bạn đổi lại và từ đứng ngay trước nó, trên máy bạn. Ô mật khẩu và những app bạn đã loại trừ thì không lưu gì.
  - Xem, tìm và xóa từng từ hay xóa tất cả ngay trong Cài đặt.

### Đã sửa
- Câu tiếng Việt chuyển sang tiếng Anh giữa chừng thì `how` không còn thành `hơ`: `rất nhiều problems with how it`, `không hiểu how to`.
- Gõ thông minh đoán đúng thêm nhiều chỗ:
  - Chữ chat `wá`: `mệt wá`, `vui wá` không còn thành `mệt was`.
  - Tên file và trang web: `car.jpg`, `max.com` không bị thêm dấu.
  - Tên và từ có gạch nối: `Scooby-Doo`, `Wi-Fi`.
  - Câu tiếng Anh: `These books`, `Monica did it`.
  - `[fix]` giữ nguyên trong ngoặc vuông, `sus` không còn thành `sú`.
  - Từ cuối dòng trên không còn ảnh hưởng tới từ đầu dòng dưới.

## 0.3.2

### Đã sửa
- Gõ thông minh giờ nhìn cả từ đứng trước nên đoán đúng hơn:
  - Chen một từ tiếng Anh vào câu tiếng Việt thì từ sau không bị kéo theo: `Hotel bên kia`, `Healer bên mình`, `Team meeting cả buổi sáng`.
  - Gõ câu tiếng Anh ít bị đổi nhầm hơn: `The car`, `Her car`, `The cow`.
  - Từ tiếng Anh hay dùng trong câu tiếng Việt được giữ lại: `con hero này`, `quán bar`, `cái box này`, `bấm reset`.
  - `There's` không còn thành `Thể's`, và những từ như `fuelling`, `Altmann` không bị mất chữ nữa.
  - Nhiều từ tiếng Anh hay chen vào câu tiếng Việt không còn bị đổi thành chữ lạ: `pair` thành `pải`, `wax` thành `ữa`, `nerf` thành `nè`, `burst` thành `bút`.
  - Tên riêng viết hoa ở giữa câu được giữ nguyên: `anh Max`, `iPhone 15 Pro Max`, `ở Los Angeles`, `cậu Queen`. Tên Việt như `Lân`, `Hân`, `Lê` vẫn có dấu.
  - Từ tiếng Anh và con số trong ngoặc vuông, ngoặc nhọn ít bị đổi nhầm hơn: `[test]`, `{first}`, `a[0]`. Chữ tiếng Việt gõ bằng `[` và `]` vẫn như cũ.
  - Từ đầu câu chưa đoán được thì đợi gõ xong từ thứ hai goKeys sẽ sửa lại: `This sinh` thành `Thí sinh`, `Đi you` thành `Did you`, `Thế people` thành `These people`, `Thể could` thành `There could`, `Chaos lòng` thành `Cháo lòng`, `Chef thái` thành `Chè thái`.
  - Đường dẫn, địa chỉ mail và tên biến không bị thêm dấu: `/var/log`, `@nerf_this`, `car_id`, `car@test.com`. `và/hoặc`, `20/cái` vẫn như cũ.
  - Chữ kéo dài giữ đúng dấu: `quáaa`, `nhàa`, `rồii` không còn thành `quasaaa`, `nhafaa`, `rooifi`.
  - Bấm ⌃⌥Z để đổi `thuê cả` thành `thuê car` không còn làm `cả nhà` thành `car nhà`. Từ nào cả hai cách đọc đều hay dùng thì goKeys chỉ nhớ theo từ đứng trước.
  - Nếu goKeys sửa nhầm từ đầu câu, bấm ⌃⌥Z để lấy lại từ cũ. Bấm thêm lần nữa thì từ đầu trở về bản đã sửa, còn từ cuối được đổi nếu có cách đọc khác.
  - Không còn ra những chữ tiếng Việt không có thật: `cart` thành `cảt`, `exp` thành `ẽp`, `Nginx` thành `Ngĩn`.
  - `her` trong câu tiếng Anh không còn thành `hẻ`.
  - `bên`, `bún`, `móp` ít bị đổi nhầm thành `been`, `buns`, `mops`.

## 0.3.1

### Đã sửa
- Bật Gõ thông minh mà gõ từ tiếng Anh có hai chữ giống nhau thì bị mất một chữ: `password` thành `pasword`, `coffee` thành `cofee`, `error` thành `eror`.
- `week`, `weekend`, `wood` không còn thành `ưêk`, `ưêkend`, `ưôd`.

Lúc đang gõ bạn vẫn thấy `pasword`, bấm dấu cách, dấu câu hoặc Enter thì goKeys mới sửa lại thành `password`. Mấy từ trùng với tiếng Việt như `car` (cả) hay `her` (hẻ) thì vẫn có lúc đoán sai. Lúc đó cứ gõ đúp chữ cuối như bình thường (`carr` ra `car`), hoặc bấm <kbd>⌃</kbd> <kbd>⌥</kbd> <kbd>Z</kbd> để đổi lại từ vừa gõ.

## 0.3.0

> **Đang dùng 0.2.0 hoặc cũ hơn thì phải cấp quyền lại một lần.** Vào **Cài đặt hệ thống → Quyền riêng tư & Bảo mật → Trợ năng**, chọn goKeys, bấm **–** để xoá rồi thêm lại. Nếu thấy goKeys trong mục **Giám sát đầu vào** thì xoá luôn, không cần thêm lại. Các bản sau cập nhật sẽ không mất quyền nữa.

### Mới
- Làm lại giao diện cửa sổ cài đặt và bảng trên thanh menu. Cài đặt chia thành sáu trang cho dễ tìm.
- Cài và cập nhật được bằng Homebrew: `brew install --cask centopw/tap/gokeys`.
- Phần cấp quyền lúc mới cài dễ làm theo hơn, có một bảng nhỏ nằm cạnh Cài đặt hệ thống để bạn kéo thẳng goKeys vào danh sách.
- Thêm trang Ủng hộ goKeys, quét VietQR là được.

### Thay đổi
- Giờ chỉ cần cấp một quyền là Trợ năng, không cần Giám sát đầu vào nữa.
- Trước đây goKeys cũ còn sót trong Giám sát đầu vào có thể làm bạn không gõ được mà không báo gì. Giờ goKeys sẽ báo, chỉ cách xoá và tự chạy lại sau khi bạn xoá xong.
- Gõ thông minh (thử nghiệm) chạy tốt hơn với VNI: gõ từ tiếng Anh không bị biến thành tiếng Việt.
- Đổi giấy phép sang GPL 3.0, có ghi nguồn OpenKey.

### Đã sửa
- Bật/tắt âm thanh khi chuyển Việt / Anh trong cửa sổ cài đặt mà không lưu.
- Đang xem trang khác trong cài đặt thì tự nhảy về trang Bộ gõ.
- Ô Gõ thử không ra tiếng Việt khi đang ở chế độ tiếng Anh, gõ dài thì bị che mất chữ.
- Phím tắt hiện thừa chữ B.
- Kéo goKeys để cấp quyền thì cửa sổ chính nhảy lên che mất.
- Bảng trên thanh menu bị cụt và hiện cả ba nút đóng, thu nhỏ, phóng to.

### Còn lỗi
- Đang cấp quyền mà bấm ⌘H để ẩn goKeys thì cái bảng nhỏ không chạy theo Cài đặt hệ thống nữa. Mở lại hướng dẫn là được.

## 0.2.0

### Mới
- Có phần hướng dẫn lúc mở lần đầu: chọn kiểu gõ, chỉnh vài thói quen, cấp quyền là xong.
- Kéo thẳng goKeys vào danh sách quyền trong Cài đặt hệ thống, cấp xong tự quay lại app.
- Gõ thông minh (thử nghiệm, mặc định tắt): gõ lẫn tiếng Việt với tiếng Anh mà không phải chuyển qua lại. Đoán sai thì bấm <kbd>⌃</kbd> <kbd>⌥</kbd> <kbd>Z</kbd> để đổi lại từ vừa gõ. Chỉ chạy với Unicode.
- Gõ được khi máy đang dùng bàn phím Latin của ngôn ngữ khác, hoặc bộ gõ tiếng Nhật ở chế độ Romaji.

### Đã sửa
- Gõ chữ ngay sau dấu ngoặc bị sai. Giờ `[tooi` ra `[tôi`, gõ tắt sau dấu ngoặc cũng chạy.
- Kéo dài chữ kiểu `dungsss` bị mất dấu.
- Xoá lùi vào một từ rồi gõ tiếp thì bị mất hoặc lặp chữ.

## 0.1.0

Bản beta đầu tiên, chạy trên macOS 12 trở lên, cả chip Apple lẫn Intel.

- Gõ Telex và VNI, chuyển Việt / Anh bằng một phím tắt.
- Nhớ ngôn ngữ của từng app.
- Gõ tắt.
- Gõ và chuyển mã Unicode, TCVN3 (ABC), VNI Windows, Unicode tổ hợp, CP1258.
- Bị macOS hay app khác chặn thì có báo trên menu.
- Không kết nối mạng, không lưu những gì bạn gõ.
