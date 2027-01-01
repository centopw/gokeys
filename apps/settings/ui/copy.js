/* Every word the window and the panel say, in one place.
 *
 * The sheet is `coord-copy/COPY.md` (the coordinator's, 30 Dec): the person is a
 * native Vietnamese speaker and found the old text strange, so the strings are
 * used exactly as written there and live here once, not once per page. Nothing
 * in this file draws; `app.js` and `panel.js` read it.
 *
 * Two rules from the sheet that this table enforces by shape:
 *   - one name per thing (`T.rows`, `T.hotkey`, `T.notice`), so the window, the
 *     panel, the menu and the messages cannot drift apart;
 *   - no platform word in shared text: the few that need one are under `T.plat`,
 *     keyed by platform, and everything else names macOS' own settings panes in
 *     brackets because many Macs here run in English. */

const T = {
  /* ---- the six pages of the window, in the sidebar ----------------------- */
  pages: {
    main: "Bộ gõ",
    tat: "Gõ tắt",
    app: "Ứng dụng",
    phim: "Phím tắt",
    ma: "Chuyển mã",
    may: "Hệ thống",
  },

  /* ---- choices: label, and the second line our own list shows ------------ */
  language: [
    ["vietnamese", "Tiếng Việt", ""],
    ["english", "Tiếng Anh", "goKeys để nguyên tất cả phím"],
  ],
  method: [
    ["telex", "Telex", "aa → â, s → sắc, f → huyền"],
    [
      "vni",
      "VNI",
      "a6 → â, 1 → sắc, 2 → huyền",
    ],
    [
      "simple_telex_1",
      "Simple Telex 1",
      "Như Telex, nhưng w đứng một mình vẫn là w; phím [ ] giữ nguyên",
    ],
    ["simple_telex_2", "Simple Telex 2", "Như Telex, nhưng phím [ ] giữ nguyên"],
  ],
  encoding: [
    ["unicode", "Unicode", "Dùng cho hầu hết ứng dụng ngày nay"],
    ["tcvn3", "TCVN3 (ABC)", "Văn bản cũ dùng phông .VnTime, .VnArial"],
    ["vni_windows", "VNI Windows", "Văn bản cũ dùng phông VNI-Times"],
    ["unicode_compound", "Unicode tổ hợp", "Chỉ dùng khi ứng dụng yêu cầu"],
    ["cp1258", "CP1258", "Bảng mã tiếng Việt cũ của Windows"],
  ],
  tone: [
    ["old", "òa, úy", "Kiểu cũ, dấu ở chữ o, u"],
    ["modern", "oà, uý", "Kiểu mới, dấu ở chữ a, y"],
  ],

  /* ---- Gõ thử ------------------------------------------------------------ */
  tryHeading: "Gõ thử",
  tryPlaceholder: {
    telex: "Thử gõ: tieengs Vieetj",
    vni: "Thử gõ: tie61ng Vie65t",
  },
  tryTip: "Gõ thử tại đây với cài đặt đang chọn",

  /* ---- Chính tả và dấu --------------------------------------------------- */
  h_khi: "Chính tả và dấu",
  khi: [
    [
      "spell_checking",
      "Kiểm tra chính tả",
      "Chỉ đặt dấu khi chữ đang gõ có thể là tiếng Việt: blas vẫn là blas, không thành blá",
    ],
    /* daemon-host's switch (#428): at each word break it keeps the Vietnamese
     * reading or the keys as typed. Its words are theirs, not mine. */
    [
      "smart_typing",
      "Gõ thông minh (thử nghiệm)",
      "Giữ nguyên từ tiếng Anh khi gõ tiếng Việt · Đổi lại từ vừa gõ: ⌃⌥Z · Chỉ dùng với bảng mã Unicode",
    ],
    [
      "learn_typing",
      "Ghi nhớ từ đã sửa",
      "Lần sau goKeys gõ đúng từ bạn đã đổi lại · Chỉ lưu trên máy này · Cần bật Gõ thông minh",
    ],
  ],

  /* What smart typing remembers from ⌃⌥Z, under the switch above. */
  learned: {
    count: (n) => `Đã nhớ ${n} từ`,
    none: "Chưa nhớ từ nào",
    unreadable: "Còn tệp từ đã nhớ bị hỏng",
    show: "Xem",
    hide: "Thu gọn",
    showTip: "Xem các từ goKeys đã nhớ",
    find: "Tìm từ",
    notFound: "Không có từ này",
    more: (n) => `Còn ${n} từ nữa. Gõ vào ô tìm để thấy.`,
    times: (n) => `đã sửa ${n} lần`,
    after: (words) => `sau ${words.join(", ")}`,
    forget: (word) => `Xóa ${word}`,
    forgetTip: "goKeys sẽ quên từ này",
    forgot: (word) => `Đã quên “${word}”`,
    clear: "Xóa tất cả",
    clearTip: "Quên tất cả từ đã nhớ",
    question: "Xóa tất cả từ đã nhớ?",
    answers: [
      ["cancel", "Hủy"],
      ["clear", "Xóa tất cả"],
    ],
    cleared: "Đã xóa tất cả từ đã nhớ",
  },

  /* The rest of the typing habits live behind the reference's one disclosure. */
  advancedHeading: "Tuỳ chọn nâng cao",
  advanced: [
    [
      "restore_if_wrong_spelling",
      "Khôi phục từ không phải tiếng Việt",
      "Gõ windows vẫn ra windows, không thành ưindows · Không áp dụng khi Gõ thông minh bật",
    ],
    ["free_mark", "Bỏ dấu tự do", "Dấu nằm yên ở chữ vừa đặt. hoafn → hòan; khi tắt: hoàn"],
    ["upper_case_first_char", "Viết hoa chữ đầu câu", "Tự viết hoa sau dấu chấm và khi xuống dòng"],
  ],

  /* ---- Gõ nhanh ---------------------------------------------------------- */
  h_nhanh: "Gõ nhanh",
  nhanh: [
    [
      "quick_telex",
      "Phụ âm đôi: cc → ch",
      "cc → ch, gg → gi, kk → kh, nn → ng, pp → ph, qq → qu, tt → th",
    ],
    ["quick_start_consonant", "Phụ âm đầu: f → ph", "f → ph, j → gi. Với VNI: w → qu"],
    ["quick_end_consonant", "Phụ âm cuối: g → ng", "g → ng, h → nh, k → ch"],
    [
      "allow_consonant_zfwj",
      "Cho phép z, w, j, f đứng đầu từ",
      "Ví dụ zậy, fải vẫn được đặt dấu",
    ],
  ],

  /* ---- Phím tắt ---------------------------------------------------------- */
  h_phim: "Phím tắt",
  hotkey: {
    switch_key_status: "Chuyển Việt / Anh",
    convert_hotkey: "Chuyển mã nhanh",
  },
  phim: [
    ["switch_key_status", "Bấm để đặt phím khác"],
    ["convert_hotkey", "Chuyển mã văn bản vừa sao chép"],
  ],
  record: {
    recording: "Nhấn tổ hợp phím…",
    hint: "Esc để hủy, ⌫ để xóa phím tắt",
    refused: "Hãy nhấn kèm ⌃, ⌥ hoặc ⌘",
    unset: "Đặt phím",
  },
  clash: {
    text: "Trùng với phím Chuyển Việt / Anh",
    clear: "Bỏ phím này",
  },
  beep: ["beep", "Phát âm thanh khi chuyển Việt / Anh", "Mỗi chế độ có một âm riêng"],
  hold: [
    ["temp_off_spelling", "Nhấn ⌃ để tạm tắt kiểm tra chính tả", "Chỉ áp dụng cho từ đang gõ"],
    ["temp_off_open_key", "Nhấn ⌘ để tạm tắt gõ tiếng Việt", "Chỉ áp dụng cho từ đang gõ"],
  ],

  /* ---- Theo ứng dụng ---------------------------------------------------- */
  h_app: "Theo ứng dụng",
  appsEmpty: "Chưa có ứng dụng nào được đặt riêng.",
  addApp: ["Thêm ứng dụng", "Chọn cách gõ riêng cho một ứng dụng"],
  appModes: [
    ["vietnamese", "Tiếng Việt"],
    ["english", "Tiếng Anh"],
    ["excluded", "Tắt goKeys"],
  ],
  keepEncoding: "Không đổi",
  removeApp: "Xóa khỏi danh sách",
  app: [
    [
      "use_smart_switch_key",
      "Nhớ Việt / Anh theo từng ứng dụng",
      "Quay lại ứng dụng nào thì dùng lại chế độ gõ lần trước ở đó",
    ],
    [
      "remember_encoding",
      "Nhớ bảng mã theo từng ứng dụng",
      "Quay lại ứng dụng nào thì dùng lại bảng mã lần trước ở đó",
    ],
  ],

  /* ---- Sửa lỗi khi gõ --------------------------------------------------- */
  h_sua: "Sửa lỗi khi gõ",
  sua: [
    [
      "fix_recommend_browser",
      "Sửa lỗi gợi ý trong trình duyệt, Excel",
      "Gợi ý tự điền không làm mất hoặc lặp chữ đang gõ",
    ],
    [
      "fix_chromium_browser",
      "Sửa lỗi riêng cho Chrome, Edge, Cốc Cốc",
      "Bật nếu chữ bị lỗi trong các trình duyệt này",
    ],
    ["send_key_step_by_step", "Gửi từng ký tự", "Chậm hơn một chút. Bật khi ứng dụng nhận thiếu hoặc sai chữ"],
    [
      "other_language",
      "Tự tắt khi bàn phím hệ thống không phải tiếng Anh",
      "Ví dụ khi chuyển sang bàn phím tiếng Nhật",
    ],
    [
      "perform_layout_compat",
      "Hỗ trợ bàn phím Dvorak, Colemak",
      "Gõ Telex đúng khi không dùng bàn phím QWERTY",
    ],
  ],

  /* ---- Gõ tắt ----------------------------------------------------------- */
  h_tat: "Gõ tắt",
  macro: {
    heading: "Gõ tắt",
    keyField: "Từ gõ tắt",
    valueField: "Nội dung đầy đủ",
    add: "Thêm",
    empty: "Chưa có từ gõ tắt. Ví dụ: hn → Hà Nội",
    all: (count) => `Xem tất cả (${count})`,
    collapse: "Thu gọn",
    import: "Nhập từ tệp…",
    export: "Xuất ra tệp…",
    saved: "Đã lưu",
    deleted: (key) => `Đã xóa “${key}”`,
    undo: "Hoàn tác",
    imported: (count) => `Đã nhập ${count} từ gõ tắt`,
    replaced: (key) => `“${key}” đã có, nội dung mới sẽ thay nội dung cũ`,
    importQuestion: (file, own) => `Tệp có ${file} từ gõ tắt, bảng hiện có ${own}.`,
    importAnswers: [
      ["cancel", "Hủy"],
      ["replace", "Thay cả bảng"],
      ["keep", "Thêm từ mới, giữ từ cũ"],
    ],
  },
  macroToggles: [
    ["use_macro", "Bật gõ tắt", "Gõ hn rồi nhấn phím cách sẽ ra Hà Nội"],
    ["auto_caps_macro", "Viết hoa theo từ gõ tắt", "vn → Việt Nam, VN → VIỆT NAM"],
    [
      "use_macro_in_english_mode",
      "Dùng cả ở chế độ tiếng Anh",
      "Từ gõ tắt vẫn được thay khi tắt tiếng Việt",
    ],
  ],

  /* ---- Chuyển mã -------------------------------------------------------- */
  h_ma: "Chuyển mã",
  convert: {
    title: "Chuyển văn bản vừa sao chép",
    tip: "Dùng khi văn bản cũ bị lỗi phông",
    from: "từ",
    to: "sang",
    case: "chữ",
    fromLabel: "Bảng mã gốc",
    toLabel: "Chuyển sang",
    caseLabel: "Kiểu chữ",
    removeMarks: ["convert.remove_marks", "Bỏ dấu tiếng Việt", "Tiếng Việt → Tieng Viet"],
    alert: ["alert_when_done", "Báo khi chuyển xong", ""],
    cases: [
      ["none", "Giữ nguyên chữ hoa, thường"],
      ["upper", "Viết hoa tất cả"],
      ["lower", "Viết thường tất cả"],
      ["first_letter", "Viết hoa đầu câu"],
      ["each_word", "Viết hoa mỗi từ"],
    ],
    run: "Chuyển ngay",
    sameCharset: "Hãy chọn hai bảng mã khác nhau",
    emptyClipboard: "Chưa có văn bản nào được sao chép",
    done: "Đã chuyển xong. Dán để dùng.",
    preview: "Thử với một đoạn văn bản",
    source: "Dán văn bản vào đây",
    result: "Kết quả",
    copy: "Sao chép kết quả",
    save: "Lưu thành tệp…",
  },

  /* ---- Hệ thống --------------------------------------------------------- */
  h_may: "Hệ thống",
  system: [
    ["launch_at_login", "Tự mở khi bật máy", "goKeys chạy sẵn sau khi đăng nhập"],
    ["show_icon_on_dock", "Hiện biểu tượng trên Dock", "", "mac"],
    ["gray_icon", "Biểu tượng đơn sắc", "Cùng màu với các biểu tượng khác trên thanh menu", "mac"],
  ],
  permissionWord: { granted: "đã cấp", missing: "chưa cấp", unknown: "chưa kiểm tra" },
  technical: {
    summary: "Thông tin kỹ thuật",
    keys: "Số phím đã nhận",
    latency: "Thời gian xử lý một phím",
    dropped: "Phím bị bỏ sót",
    uptime: "Đã chạy được",
    lastError: "Lỗi gần nhất",
    none: "Không có",
    copy: "Sao chép thông tin lỗi",
  },
  reset: {
    label: "Khôi phục mặc định",
    detail: "Bảng gõ tắt và danh sách ứng dụng được giữ nguyên",
    question: "Khôi phục mặc định?",
    answers: [
      ["cancel", "Hủy"],
      ["reset", "Khôi phục mặc định"],
    ],
  },
  repo: "Mã nguồn trên GitHub",
  version: (version) => `Phiên bản ${version}`,

  /* ---- footer ----------------------------------------------------------- */
  footer: {
    status: {
      healthy: "Đang hoạt động",
      paused: "Tạm dừng",
      off: "goKeys chưa chạy",
      noPermission: "Chưa có quyền gõ",
      oldEntry: "Còn một mục cũ cần xoá",
    },
    failed: (what) => `${what} không thành công. Hãy thử lại.`,
  },

  /* ---- notices: title, detail, buttons ---------------------------------- */
  permissionFix: "Cấp quyền",
  notice: {
    permission: {
      title: "goKeys chưa được phép gõ",
      detail: "Bật Trợ năng (Accessibility) cho goKeys trong Cài đặt hệ thống.",
      go: "Mở hướng dẫn",
      again: "Cấp quyền lại từ đầu",
    },
    partial: {
      title: "Còn một mục cũ cần xoá",
      detail: "Chọn goKeys cũ trong Giám sát đầu vào rồi bấm nút –. Không cần thêm lại.",
      go: "Mở Cài đặt hệ thống",
    },
    stale: {
      title: "Cần cấp quyền lại",
      detail: "goKeys vừa được cập nhật nên quyền cũ không còn dùng được.",
      go: "Mở Cài đặt hệ thống",
      again: "Cấp quyền lại từ đầu",
    },
    revoked: {
      title: "Quyền gõ vừa bị tắt",
      detail: "Cấp lại quyền để tiếp tục gõ tiếng Việt.",
      go: "Mở Cài đặt hệ thống",
    },
    offline: {
      title: "goKeys chưa chạy",
      detail: "Cài đặt vẫn được lưu và áp dụng khi goKeys chạy.",
      go: "Bật goKeys",
    },
    offlineFailed: {
      title: "goKeys chưa chạy được",
      go: "Bật goKeys",
    },
    /* <name> is the other engine: VieKeys or OpenKey. */
    engine: (name) => ({
      title: `${name} đang chạy`,
      detail: "goKeys tạm dừng để chữ không bị gõ hai lần.",
      go: `Thoát ${name}`,
    }),
    paused: (app) => ({
      title: "goKeys đang tạm dừng",
      detail: `${app} đang bảo vệ ô mật khẩu. goKeys tự gõ lại khi bạn rời ô đó.`,
    }),
    charset: (name) => ({
      title: `Đang dùng bảng mã ${name}`,
      detail: "Hầu hết ứng dụng cần Unicode, bảng mã khác có thể làm lỗi chữ.",
      go: "Đổi sang Unicode",
    }),
    corrupt: (path) => ({
      title: "Không đọc được cài đặt cũ",
      detail: path
        ? `goKeys đang dùng cài đặt mặc định. Bản cũ được giữ tại ${path}.`
        : "goKeys đang dùng cài đặt mặc định.",
    }),
  },

  /* ---- Guided Setup A (the first-run guide and "Xem lại hướng dẫn") ------ */
  /* Guided Setup A's approved words, as the person reviewed them; the product
   * differs only where it names the real grant instead of a simulation. */
  guide: {
    open: "Mở hướng dẫn",
    review: "Xem lại hướng dẫn",
    supportTip: "Tặng sao, gửi góp ý hoặc mời goKeys một ly cà phê",
  },
  setup: {
    step: (number) => `Bước ${number}/3`,
    done: "Hoàn tất",
    optional: "Tuỳ chọn",
    skip: "Để sau",
    next: "Tiếp tục",
    back: "Quay lại",
    settings: "Tất cả cài đặt",
    backToSettings: "Về cài đặt",
    finish: "Xong",
    later: "Lúc khác",
    /* One page per entry: heading and the sentence under it. */
    pages: [
      {
        title: "Chọn kiểu gõ",
        detail: "Gõ thử ngay tại đây, chưa cần cấp quyền.",
      },
      {
        title: "Thói quen gõ",
        detail: "Chọn phím tắt và cách goKeys hoạt động.",
      },
      {
        title: "Quyền truy cập",
        /* Two lines at 760x560: the three moves and the way out below need the
         * room, and this sentence is the whole of what the permission is for. */
        detail: "goKeys đọc phím để ghép dấu và gõ vào ứng dụng khác. Nội dung chỉ nằm trên máy.",
      },
      {
        title: "Sẵn sàng gõ",
        detail: "",
      },
      {
        title: "Ủng hộ goKeys",
        detail: "Nếu goKeys giúp bạn gõ tiếng Việt dễ hơn, bạn có thể góp sức để bộ gõ ngày càng tốt hơn.",
      },
    ],
    typing: {
      label: "Gõ thử",
      placeholderTelex: "Thử gõ: tieengs Vieetj",
      placeholderVni: "Thử gõ: tie61ng Vie65t",
      tip: "Gõ thử với cài đặt đang chọn",
      methodTip: "Gõ thử tại đây, chưa cần cấp quyền",
    },
    prefs: {
      shortcut: "Đổi Việt / Anh",
      shortcutTip: "Bấm để đặt phím khác",
      tone: "Đặt dấu",
      memory: "Nhớ ngôn ngữ từng ứng dụng",
      memoryTip: "Quay lại ứng dụng nào thì dùng lại chế độ gõ lần trước ở đó",
      startup: "Khởi động cùng máy",
      startupTip: "goKeys chạy sẵn sau khi đăng nhập",
    },
    access: {
      accessibility: "Trợ năng",
      /* The three moves the grant takes, on the page itself, and the status
       * with them: only the first can be known (the page opened the pane); the
       * other two wait for the daemon's grant, so nothing here says the person
       * has done them. `removeOld` is the move for the one state where the
       * grant that stops typing is an OLD goKeys entry in Giám sát đầu vào: it
       * is already on, so the person takes it out with "–" and adds nothing. */
      way: {
        open: { label: "Mở Cài đặt hệ thống", detail: "Quyền riêng tư & Bảo mật › Trợ năng" },
        drag: { label: "Kéo goKeys vào danh sách", detail: "Kéo biểu tượng goKeys sang danh sách Trợ năng" },
        switch: { label: "Bật công tắc của goKeys", detail: "Công tắc bên cạnh goKeys chuyển sang xanh" },
        removeOld: {
          label: "Xoá goKeys khỏi Giám sát đầu vào",
          detail: "Chọn goKeys trong danh sách rồi bấm nút –. Không cần thêm lại.",
        },
      },
      /* The move the person is on says this while System Settings is beside us:
       * a wait, not an instruction. */
      waiting: "Đang chờ bạn bật goKeys…",
      waitingRemove: "Đang chờ bạn xoá mục cũ…",
      /* The footer carries the action, not the whole name: the move above it
       * already says "Mở Cài đặt hệ thống", and three buttons have to fit in
       * one row at 760 wide. */
      reopen: "Mở lại Cài đặt",
      openMonitor: "Mở Giám sát đầu vào",
      start: "Bật goKeys",
      starting: "Đang bật goKeys…",
      stillDown: "goKeys vẫn chưa chạy. Mở goKeys trong thư mục Ứng dụng rồi quay lại đây.",
      missingList: "Chưa thấy goKeys trong danh sách? Bấm nút + rồi chọn goKeys.",
      downTitle: "goKeys chưa chạy",
      downDetail: "Bấm Bật goKeys để tiếp tục.",
      /* The banner cannot take the keyboard, so the same way back to the drag
       * picture is offered here, where the keyboard does reach. */
      again: "Chưa thấy goKeys? Kéo lại",
      noBundleTitle: "Chưa thấy goKeys.app",
      noBundleDetail: "Bấm nút + trong danh sách Trợ năng rồi chọn goKeys.",
      missingTitle: "Chưa cấp quyền Trợ năng",
      partialTitle: "Còn một mục cũ cần xoá",
      staleTitle: "Cần cấp quyền lại",
      staleDetail:
        "goKeys vừa được cập nhật nên mục cũ không còn dùng được. Xoá mục cũ rồi kéo goKeys vào lại.",
      revokedTitle: "Quyền gõ vừa bị tắt",
      revokedDetail: "Cấp lại quyền để tiếp tục gõ tiếng Việt.",
      open: "Mở Cài đặt",
      help: "Đã bật nhưng vẫn chưa gõ được?",
      helpDetail:
        "Trong Trợ năng, xoá goKeys khỏi danh sách, thêm lại từ Ứng dụng rồi bật công tắc. Còn một mục goKeys cũ trong Giám sát đầu vào thì chọn nó rồi bấm nút –; không cần thêm lại.",
    },
    ready: {
      menu: "Thanh menu",
      menuDetail: "Chọn biểu tượng để đổi kiểu gõ.",
      method: "Kiểu gõ",
      hint: (chord) =>
        chord === "chưa đặt"
          ? "Chọn V hoặc E trên thanh menu để đổi ngôn ngữ."
          : `Nhấn ${chord} để đổi giữa tiếng Việt và tiếng Anh.`,
    },
    captions: {
      method: (method) => (method === "vni" ? "e + 6 + 1" : "e + e + s"),
      prefs: (chord) => (chord === "chưa đặt" ? "Đặt phím" : chord),
      access: "Trợ năng → Bật goKeys",
      partial: "Giám sát đầu vào → Xoá goKeys",
      ready: "V",
      support: "Cảm ơn bạn!",
    },
    failed: (what) => `${what} không thành công. Hãy thử lại.`,
  },

  /* ---- the panel -------------------------------------------------------- */
  panel: {
    titleKnown: (app) => `Gõ trong ${app}`,
    title: "Chế độ gõ",
    switchLabel: "Phím chuyển",
    typingIn: "Đang gõ trong",
    waiting: "Chờ cấp quyền",
    waitingRemove: "Chờ xoá mục cũ",
    methodHeading: "Kiểu gõ",
    encodingLabel: "Bảng mã",
    modeLabel: "Cách gõ",
    languageLabel: "Ngôn ngữ",
    toneLabel: "Đặt dấu",
    rows: {
      khi: "Chính tả và dấu",
      tat: (count) => (count === 1 ? "1 từ" : `${count} từ`),
      app: (count) => `${count} ứng dụng`,
      phim: "",
      may: "",
    },
    allSettings: "Tất cả cài đặt",
    quit: "Thoát goKeys",
    appsEmpty: "Chưa có ứng dụng nào được đặt riêng.",
  },

  /* ---- the few words that name the platform ----------------------------- */
  /* One table, so a Windows build says its own words in the same places. */
  plat: {
    macos: {
      settingsApp: "Cài đặt hệ thống",
      accessibility: "Trợ năng (Accessibility)",
      dock: "Dock",
      menuBar: "thanh menu",
    },
  },
};

/* A name for a platform; unknown platforms fall back to the Mac's words,
 * which are the only ones this build ships. */
function platWords() {
  return T.plat.macos;
}
