/* Runs only in check-design.mjs's disposable copy of the reference. */
window.addEventListener("load", async () => {
  const report = (designReport) => parent.postMessage({ designReport }, "*");
  const find = (selector) => document.querySelector(selector);
  const click = (selector) => find(selector).click();
  const next = () => click("[data-do=next]");
  const key = (key, init = {}) => document.activeElement.dispatchEvent(
    new KeyboardEvent("keydown", { key, bubbles: true, cancelable: true, ...init }),
  );
  function check(ok, message) {
    if (!ok) throw Error(`${document.documentElement.dataset.scene} · ${message}`);
  }
  function focus(selector) {
    check(document.activeElement.matches(selector), `Focus should be on ${selector}`);
    check(find("[data-ring]") === document.activeElement &&
      document.querySelectorAll("[data-ring]").length === 1, "Expected one focus ring on the active control");
  }
  const params = new URLSearchParams(location.search);
  const reduced = params.get("reduced") === "1";
  function motion(name) {
    const active = document.getAnimations();
    if (reduced) {
      check(!active.length, "Motion must stop when reduced motion is requested");
    } else {
      check(active.some((a) => a.animationName === name), `Missing ${name} motion`);
      for (const a of active) {
        const { duration, iterations } = a.effect.getTiming();
        check([140, 240, 300].includes(duration) && iterations === 1, `Unexpected timing for ${name}`);
        a.finish();
      }
    }
  }

  try {
    await document.fonts.ready;
    check(`${innerWidth}x${innerHeight}` === params.get("size"), `Unexpected viewport ${innerWidth}x${innerHeight}`);
    check([...document.fonts].filter((font) => font.status === "loaded").length >= 3, "Missing bundled fonts");
    check(find("output")?.textContent === "Tiếng Việt", "Typing test must work before permission");
    check(document.documentElement.dataset.theme === params.get("theme"), "Wrong appearance");
    check(matchMedia("(prefers-reduced-motion: reduce)").matches === reduced, "Wrong motion preference");
    check(!find("select, datalist"), "Use the custom menu");
    next();
    motion("separateApps");
    focus(".hotkey");
    key("Tab");
    const tone = "#pick-modern_orthography";
    focus(tone);
    const face = find(".pickerFace");
    const box = face.getBoundingClientRect();
    const row = face.closest(".row").getBoundingClientRect();
    check(row.height >= 60 && box.height === 34 && find(tone).offsetHeight >= 44,
      "Keep a 34 px control inside a 44 px target in a 60 px row");
    check(box.top - row.top >= 12 && row.bottom - box.bottom >= 12, "Focus needs room on both sides");
    const style = getComputedStyle(face);
    check(style.outlineWidth === "2px" && style.outlineStyle === "solid", "Focus belongs on the visible face");
    check(parseFloat(style.paddingLeft) >= 12 && parseFloat(style.paddingRight) >= 12 &&
      parseFloat(style.columnGap) >= 12, "Missing dropdown padding or chevron gap");
    key("ArrowDown");
    key("End");
    motion("openChoices");
    const menu = find('[role="listbox"]:not([hidden])');
    const popup = menu.getBoundingClientRect();
    check(popup.top - box.bottom >= 11.5 && popup.bottom <= innerHeight && popup.right <= innerWidth,
      "Menu must clear the trigger and fit the window");
    check(popup.left - find("label.row .name").getBoundingClientRect().right >= 12, "Menu overlaps a row label");
    check(menu.querySelectorAll('[aria-selected="true"]').length === 1 &&
      find(tone).getAttribute("aria-activedescendant") === menu.lastElementChild.id,
      "Distinguish selection from keyboard navigation");
    key("Escape");
    focus(tone);
    check(menu.hidden && find(tone).value === "false", "Escape must cancel without changing the value");
    key("Enter");
    key("End");
    key("Enter");
    check(find(".workspaces").dataset.modern === "true", "The accent should follow the choice");
    key("Tab");
    focus("[data-key=use_smart_switch_key]");

    next();
    motion("catchLock");
    next();
    focus("#dragIcon");
    check(find(".pointerArrow path").getAttribute("d"), "The banner must point to the drop zone");
    click("#dragIcon");
    focus("#allow");
    check(find("#goRow.highlight") && !find("#allow").checked, "Adding the app must leave the switch off");
    for (const extra of [false, true]) {
      if (extra) {
        check(find(".rights .attention"), "Missing the conditional Input Monitoring step");
        next();
        focus("#allow");
      }
      click("#allow");
      focus(".osBanner .primary");
      check(!find(".osWindow [data-do=leave]"), "Only the goKeys banner can return to the app");
      click(".osBanner .primary");
    }
    motion("wakeScreen");
    next();
    motion("keyArrives");
    focus("[data-kind=star]");
    key("Tab");
    focus("[data-kind=bubble]");
    motion("sayHi");
    key("Tab");
    focus("[data-kind=cup]");
    motion("beatKey");
    click("[data-do=give]");
    motion("setCup");
    const qr = find(".matrix img");
    await qr.decode();
    check(qr.currentSrc === new URL("sample-vietqr.png", document.baseURI).href &&
      find(".bankSample figcaption").textContent.includes("Không thể chuyển tiền") &&
      !find(".qrContent input, .qrContent [role=combobox]"), "Keep the demo QR labelled and amount-free");
    key("Escape");
    focus("[data-kind=cup]");
    next();
    motion("unfoldMenu");
    check(find(".pop").offsetWidth === 348, "Panel width must match the Tauri window");
    key("z", { code: "KeyZ", altKey: true });
    focus(".lang input[value=english]:checked");
    click("[data-do=settings]");
    click("[data-do=tab-text]");
    find("[name=short]").value = "draft";
    click(".supportNav");
    key("Escape");
    focus(".supportNav");
    check(find("[name=short]").value === "draft", "Keep the previous Settings tab and draft");
    report("ok");
  } catch (error) {
    report(error.message);
  }
});
