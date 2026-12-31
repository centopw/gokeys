/* The optional support page: three honest ways to help goKeys, and the one
 * payment code the app ships.
 *
 *   const page = Support.mount(host)   // host: the page's content element
 *   page.play()                        // re-render, so the rows arrive again
 *   page.stop()                        // cancel and empty the host
 *   page.inQr()                        // true while the code is on screen
 *   page.back()                        // code -> list, focus on the coffee row
 *   Support.DETAILS                    // { bank, account } — see below
 *
 * The coffee method is a row that opens a view: the shipped `vietqr.svg` (a real
 * VietQR of the author's own account, checked by a reader) on a white card, the
 * bank and the number as text under it, and one copy button. The code is drawn
 * at no less than 196 px, black on white in both schemes, and nothing moves on
 * it or over it. The amount is entered in the person's banking app, so no amount
 * is in the code. Nothing here generates or recolours a payment image.
 *
 * The GitHub rows are real and open in the person's browser through the app's
 * own command; a checkout that runs this page without the app (the probe) only
 * renders it.
 */
(() => {
  "use strict";

  const REPO = "https://github.com/centopw/gokeys";
  const ISSUES = REPO + "/issues/new";

  /* The author's real details, given for this page. An empty bank or account
   * hides the method; there is no holder line, by their request. */
  const DETAILS = { bank: "MB Bank", account: "995993979" };
  const QR_SRC = "vietqr.svg";
  const QR_ALT = "Mã VietQR của goKeys: MB Bank, số tài khoản 995993979";

  const icon = (name) =>
    window.SetupArt && window.SetupArt.icon
      ? window.SetupArt.icon(name)
      : "";

  const chevron = () =>
    `<svg aria-hidden="true" width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round"><path d="m9 6 6 6-6 6"/></svg>`;

  const copyGlyph = () =>
    `<svg aria-hidden="true" width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round"><path d="M9 9h10q2 0 2 2v8q0 2-2 2H9q-2 0-2-2v-8q0-2 2-2ZM5 15H4q-2 0-2-2V5q0-2 2-2h8q2 0 2 2v1"/></svg>`;

  const hasCoffee = () =>
    Boolean(DETAILS.bank.trim() && DETAILS.account.trim());

  /* The app's link command opens the person's browser. Without it (a page
   * rendered outside the app) the press is a no-op, never a navigation of the
   * web view itself. */
  function open(url) {
    const invoke = window.__TAURI__?.core?.invoke;
    if (!invoke) return;
    invoke("open_link", { url }).catch(() => {
      // A build without the generic command still has the project page.
      if (url.startsWith(REPO)) invoke("open_repo").catch(() => {});
    });
  }

  function row(kind, glyph, title, detail, onOpen) {
    const element = document.createElement(onOpen ? "button" : "div");
    if (onOpen) {
      element.type = "button";
      element.addEventListener("click", onOpen);
    } else {
      // A row with nothing to open still answers: the keyboard lights its
      // reaction, so the hearts are not a pointer-only reward.
      element.tabIndex = 0;
    }
    element.className = "supportLink";
    element.dataset.kind = kind;
    element.innerHTML = `${icon(glyph)}<span><span>${title}</span><small>${detail}</small></span>${onOpen ? chevron() : ""}`;
    return element;
  }

  /* The number as text, with the one button that copies it. */
  function copyAccount() {
    const button = document.createElement("button");
    button.type = "button";
    /* A name that does not change when the label does: the click renames this
     * button to "Đã sao chép", and a check that walked the page afterwards must
     * still see the same control. */
    button.id = "copy-account";
    button.className = "textbtn";
    button.innerHTML = `${copyGlyph()}<span>Sao chép số tài khoản</span>`;
    button.addEventListener("click", () => {
      const invoke = window.__TAURI__?.core?.invoke;
      if (!invoke) return;
      invoke("clipboard_write", { text: DETAILS.account })
        .then(() => {
          button.querySelector("span").textContent = "Đã sao chép";
        })
        .catch(() => {});
    });
    return button;
  }

  /* The details as one line under the code, beside the button that copies the
   * number: the card above already says what it is for. */
  function bank() {
    const block = document.createElement("div");
    block.className = "supportBank";
    block.dataset.bank = "";
    const line = document.createElement("span");
    line.textContent = DETAILS.bank + " · ";
    const number = document.createElement("b");
    number.textContent = DETAILS.account;
    line.append(number);
    block.append(line, copyAccount());
    return block;
  }

  /* The payment code on its white card: the card holds nothing but the code, so
   * the white margin is the same on all four sides. The image is the shipped
   * file, never recoloured, cropped or scaled below 196 px. */
  function qrPage() {
    const page = document.createElement("div");
    page.className = "supportIntro qrContent";
    page.dataset.page = "support";
    page.dataset.view = "qr";

    const intro = document.createElement("div");
    intro.className = "intro";
    intro.innerHTML = `<h1 tabindex="-1">Mời một ly cà phê</h1><p>Quét mã VietQR bên dưới. Bạn tự nhập số tiền ủng hộ trong ứng dụng ngân hàng.</p>`;

    const sample = document.createElement("figure");
    sample.className = "bankSample";
    sample.dataset.qr = "";
    const matrix = document.createElement("div");
    matrix.className = "matrix";
    matrix.innerHTML = `<img src="${QR_SRC}" width="245" height="245" decoding="async" alt="${QR_ALT}">`;
    sample.append(matrix);

    page.append(intro, sample, bank());
    return page;
  }

  function listPage() {
    const page = document.createElement("div");
    page.className = "supportIntro";
    page.dataset.page = "support";
    page.dataset.view = "list";

    const intro = document.createElement("div");
    intro.className = "intro";
    intro.innerHTML =
      "<h1 tabindex=\"-1\">Ủng hộ goKeys</h1><p>Nếu goKeys giúp bạn gõ tiếng Việt dễ hơn, bạn có thể góp sức để bộ gõ ngày càng tốt hơn.</p>";

    const list = document.createElement("div");
    list.className = "supportList";
    list.append(
      row("star", "star", "Tặng sao trên GitHub", "Giúp nhiều người biết đến goKeys.", () => open(REPO)),
      row("bubble", "bubble", "Gửi góp ý", "Báo lỗi hoặc đề xuất tính năng trên GitHub.", () =>
        open(ISSUES),
      ),
    );
    /* The cup row exists only once there are real details to show, and it opens
     * the code rather than hiding it below the list. */
    if (hasCoffee()) {
      list.append(row("cup", "cup", "Mời một ly cà phê", "Ủng hộ qua VietQR bằng ứng dụng ngân hàng.", openQr));
    }

    page.append(intro, list);
    return page;
  }

  let host = null;
  let view = "list";

  /* `focus` is where the person lands after a view change: the code's title on
   * the way in, the row they came from on the way back. A redraw for any other
   * reason moves nothing. */
  function render(focus = "") {
    if (!host) return;
    host.replaceChildren(hasCoffee() && view === "qr" ? qrPage() : listPage());
    if (focus === "title") host.querySelector("[data-view=qr] h1")?.focus();
    if (focus === "cup") host.querySelector("[data-kind=cup]")?.focus();
  }

  function openQr() {
    view = "qr";
    render("title");
  }

  function back() {
    if (view !== "qr") return false;
    view = "list";
    render("cup");
    return true;
  }

  window.Support = {
    DETAILS,
    REPO,
    ISSUES,
    hasCoffee,
    mount(element) {
      if (!element || element.nodeType !== 1) {
        return { play() {}, stop() {}, back() { return false; }, inQr: () => false };
      }
      host = element;
      view = "list";
      render();
      return {
        play: () => render(),
        inQr: () => view === "qr",
        back,
        stop() {
          for (const animation of host.getAnimations({ subtree: true })) animation.cancel();
          host.replaceChildren();
          host = null;
        },
      };
    },
  };
})();
