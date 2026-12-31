/* The optional support page: three honest ways to help goKeys, and the one
 * constant the coffee method waits for.
 *
 *   const page = Support.mount(host)   // host: the page's content element
 *   page.play()                        // re-render, so the rows arrive again
 *   page.stop()                        // cancel and empty the host
 *   Support.DETAILS                    // { bank, account, holder } — see below
 *
 * Nothing here invents an account or draws a payment image. The coffee method
 * does not exist on screen while DETAILS is empty; filling it in shows the bank,
 * the account number and the holder as text, plus a copy button, and the amount
 * is entered in the person's banking app, as the guide says. No QR image is
 * shipped, and none is generated.
 *
 * The GitHub rows are real and open in the person's browser through the app's
 * own command; a checkout that runs this page without the app (the probe) only
 * renders it.
 */
(() => {
  "use strict";

  const REPO = "https://github.com/centopw/gokeys";
  const ISSUES = REPO + "/issues/new";

  /* The person's own bank details, once they exist. Empty means the method is
   * not offered at all. Nothing here is a sample. */
  const DETAILS = { bank: "", account: "", holder: "" };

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

  /* The coffee method as text: bank, number, holder, and one copy button. */
  function bank() {
    const block = document.createElement("div");
    block.className = "supportBank";
    block.dataset.bank = "";
    for (const [name, value] of [
      ["Ngân hàng", DETAILS.bank],
      ["Số tài khoản", DETAILS.account],
      ["Chủ tài khoản", DETAILS.holder],
    ]) {
      if (!value.trim()) continue;
      const line = document.createElement("span");
      line.textContent = name + ": ";
      const strong = document.createElement("b");
      strong.textContent = value;
      line.append(strong);
      block.append(line);
    }
    const copy = document.createElement("button");
    copy.type = "button";
    copy.className = "textbtn";
    copy.innerHTML = `${copyGlyph()}<span>Sao chép số tài khoản</span>`;
    copy.addEventListener("click", () => {
      const invoke = window.__TAURI__?.core?.invoke;
      if (!invoke) return;
      invoke("clipboard_write", { text: DETAILS.account }).then(() => {
        copy.querySelector("span").textContent = "Đã sao chép";
      }).catch(() => {});
    });
    block.append(copy);
    return block;
  }

  function build(host) {
    const page = document.createElement("div");
    page.className = "supportIntro";
    page.dataset.page = "support";

    const intro = document.createElement("div");
    intro.className = "intro";
    intro.innerHTML =
      "<h1>Ủng hộ goKeys</h1><p>Nếu goKeys giúp bạn gõ tiếng Việt dễ hơn, bạn có thể góp sức để bộ gõ ngày càng tốt hơn.</p>";

    const list = document.createElement("div");
    list.className = "supportList";
    list.append(
      row("star", "star", "Tặng sao trên GitHub", "Giúp nhiều người biết đến goKeys.", () =>
        open(REPO),
      ),
      row("bubble", "bubble", "Gửi góp ý", "Báo lỗi hoặc đề xuất tính năng trên GitHub.", () =>
        open(ISSUES),
      ),
    );
    /* The cup row exists only once there are real details to show. */
    if (hasCoffee()) {
      /* The details are already below the row: nothing to press, nothing hidden. */
      list.append(row("cup", "cup", "Mời một ly cà phê", "Ủng hộ qua ứng dụng ngân hàng của bạn."), bank());
    }

    page.append(intro, list);
    host.replaceChildren(page);
  }

  window.Support = {
    DETAILS,
    REPO,
    ISSUES,
    hasCoffee,
    mount(host) {
      if (!host || host.nodeType !== 1) return { play() {}, stop() {} };
      build(host);
      return {
        play: () => build(host),
        stop() {
          for (const animation of host.getAnimations({ subtree: true })) animation.cancel();
          host.replaceChildren();
        },
      };
    },
  };
})();
