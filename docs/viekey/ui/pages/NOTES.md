# VieKeys — các trang còn lại

Mỗi trang là một HTML tự chứa, dùng đúng token của `design.html`; sidebar highlight đúng leaf của trang, rail chỉ giữ ở nơi nó mang thông tin thật.
- Sidebar khớp design.html hiện tại: leaf "Tổng quan" (icon i-pulse) đứng đầu nhóm "Gõ", ngay sau group header; 7 leaf còn lại và các số đếm giữ nguyên.
- Mọi trang mang cùng ba tab `[Tổng quan][Bộ gõ][Gõ tắt]`, không thêm không bớt. Chỉ trang sở hữu tab mới bật `.on`: `tong-quan` bật "Tổng quan", `go-tat` bật "Gõ tắt"; bốn trang còn lại (Phím tắt, Ứng dụng, Quyền truy cập, Chuyển mã) không bật tab nào nên strip vẫn đủ ba tab, không có khoảng trống. Dấu ✕ chỉ nằm trên tab đang bật.

- `tong-quan.html` — sức khoẻ bắt phím (event tap, ứng dụng đích, độ trễ, phím rơi, lỗi gần nhất, lần chạy), 4 KPI, 3 lần chuyển gần đây; rail: từ đang gõ, hệ thống, theo ứng dụng, gõ tắt, hôm nay; composer gõ thử.
- `phim-tat.html` — 5 phím tắt với chip bấm-sửa-được, trạng thái "đang ghi tổ hợp", cảnh báo trùng ⌃⌥X, 3 thao tác gần đây; không rail (dùng hết chiều rộng).
- `go-tat.html` — tìm kiếm, nhập/xuất .txt, 8 hàng (vn → Việt Nam…) có switch từng mục, trạng thái bảng: đang bật / không khớp / bảng trống; không rail; composer gõ thử.
- `ung-dung.html` — khung kéo app từ Finder, bảng 4 app (bundle id, chế độ, bảng mã; Terminal loại trừ), quy tắc áp dụng, trạng thái; rail: app đang mở, mặc định cho app mới, đổi gần đây, quyền.
- `quyen-truy-cap.html` — thẻ Trợ năng đã cấp với tile kéo cỡ đầy đủ, 4 trạng thái (đang chờ / đã cấp / một phần nêu tên app / mục cũ + Bắt đầu lại), Giám sát đầu vào, phạm vi đã cấp, 3 bước xử lý mục cũ; không rail.
- `chuyen-ma.html` — TCVN3 (ABC) → Unicode dựng sẵn, đoạn văn thật (nguồn hiện đúng kiểu một byte, kết quả đủ dấu), 3 ký tự đã sửa, chép kết quả; không rail.
- Ảnh: `../shots/pages/<name>-1440x900.png` và `-1280x800.png`; mọi trang vừa khít cả hai cỡ, không cắt nội dung.
- lowchrome (1440x900 và 1280x800): chỉ còn `error[chrome-bloat]` 87–93% do shell bắt buộc — `design.html` gốc cũng 87,3%; mọi finding token / contrast / alignment / cta-fight đã sửa.
- `BRIEF-design.md` không do trang này sửa (mtime 15:00:38, text không đổi).
