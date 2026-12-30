(async () => {
  // A marker first: a probe that never starts and one that dies are different
  // faults.
  document.body.append(Object.assign(document.createElement("pre"), { id: "probe-start", textContent: "probe-started" }));
  const report = (checks, fatal) => {
    const pre = Object.assign(document.createElement("pre"), {
      id: "controls-report",
      textContent: JSON.stringify({ checks, fatal: fatal || null, rm: matchMedia("(prefers-reduced-motion: reduce)").matches }),
    });
    document.body.append(pre);
  };
  window.addEventListener("error", (event) => report([], String(event.message) + " @" + event.lineno));
  window.addEventListener("unhandledrejection", (event) =>
    report([], String((event.reason && (event.reason.stack || event.reason.message)) || event.reason)));

  const $ = (selector) => document.querySelector(selector);
  const $$ = (selector) => [...document.querySelectorAll(selector)];
  const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms));
  const settle = () => sleep(90);
  const menuEl = () => document.getElementById("gk-menu");
  const tip = () => document.getElementById("gk-tip");
  const tipShown = () => Boolean(tip());
  const err = (why) => {
    throw new Error(why);
  };
  const ok = (value, why) => {
    if (!value) err(why);
  };
  const eq = (value, want, why) => {
    if (value !== want) err(why + " (saw " + JSON.stringify(value) + ", want " + JSON.stringify(want) + ")");
  };
  const demo = window.demo;
  const reset = async () => {
    Menu.close();
    Tip.hide();
    document.activeElement?.blur?.();
    demo.reset();
    await sleep(20);
  };
  const mouse = (node, type, extra = {}) => {
    const rect = node.getBoundingClientRect();
    node.dispatchEvent(new MouseEvent(type, {
      bubbles: true, cancelable: true, view: window, button: 0,
      buttons: type === "mouseup" ? 0 : 1,
      clientX: extra.x ?? rect.left + Math.min(rect.width / 2, 12),
      clientY: extra.y ?? rect.top + rect.height / 2,
      ...extra,
    }));
  };
  const key = (name, extra = {}) => {
    const event = new KeyboardEvent("keydown", { key: name, bubbles: true, cancelable: true, ...extra });
    (document.activeElement || document.body).dispatchEvent(event);
    return event;
  };
  // The event the browser sends for a scroll, on the element it sends it for.
  // Setting scrollTop would also queue a native event that Chrome delivers a
  // beat later, and that late event would land in whichever check runs next.
  const scroll = (node) => node.dispatchEvent(new Event("scroll"));
  const pointer = (node, type, extra = {}) =>
    node.dispatchEvent(new PointerEvent(type, { bubbles: true, cancelable: true, pointerType: "mouse", isPrimary: true, ...extra }));
  const activeRow = () => $(".gk-opt[data-active]");
  const rowLabel = () => {
    const label = activeRow()?.querySelector(".gk-lbl");
    return label ? label.childNodes[0].nodeValue.trim() : null;
  };
  const labelOf = (button) => (button.textContent || "").trim();
  const nameOf = (button) => button.getAttribute("aria-label");
  const list = () => $$("#gk-list .gk-opt");

  const checks = [];
  const run = async (name, fn) => {
    try {
      await fn();
      checks.push({ name, pass: true });
    } catch (error) {
      checks.push({ name, pass: false, why: String(error && error.message ? error.message : error) });
    }
    await reset();
  };

  const enc = $("#enc");
  const lang = $("#lang");
  const method = $("#method");
  const apps = $("#apps");
  const short = $("#short");

  try {
    await run("static", async () => {
      eq($$("select").length, 0, "a <select> is drawn by the system");
      eq($$("[title]").length, 0, "a title attribute is on the page");
    });

    await run("aria", async () => {
      mouse(enc, "mousedown");
      await settle();
      ok(menuEl(), "the list did not open on mouse down");
      eq(enc.getAttribute("aria-haspopup"), "listbox", "aria-haspopup");
      eq(enc.getAttribute("aria-expanded"), "true", "aria-expanded while open");
      eq(enc.getAttribute("aria-controls"), "gk-list", "aria-controls");
      eq(nameOf(enc), "Bảng mã: Unicode", "the trigger's name");
      const option = document.getElementById(enc.getAttribute("aria-activedescendant"));
      ok(option && option.getAttribute("role") === "option", "aria-activedescendant does not name an option");
      eq(menuEl().querySelector("#gk-list").getAttribute("role"), "listbox", "listbox role");
      eq(menuEl().querySelector("#gk-list").getAttribute("aria-label"), "Bảng mã", "listbox label");
      eq(list().length, 5, "one option per encoding");
      eq(list()[0].getAttribute("aria-selected"), "true", "the current option is not marked selected");
      await sleep(200);
      eq(getComputedStyle(menuEl()).opacity, "1", "the open list is not drawn");
      key("Escape");
      eq(enc.getAttribute("aria-expanded"), "false", "aria-expanded after close");
      ok(!enc.hasAttribute("aria-controls"), "aria-controls left behind");
      ok(document.activeElement === enc, "focus did not return to the trigger");
    });

    await run("mouse", async () => {
      Menu.set(method, { value: "telex" });
      mouse(method, "mousedown");
      ok(menuEl(), "the list did not open on mouse down, before any mouse up");
      mouse(method, "mouseup");
      ok(menuEl(), "the mouse up of the opening click closed the list");
      const rows = list();
      mouse(rows[2], "mousemove");
      mouse(rows[2], "mouseup");
      ok(!menuEl(), "press-drag-release did not close the list");
      eq(labelOf(method), "Simple Telex 1", "press-drag-release did not land on the held item");
      eq(demo.changes.length, 1, "press-drag-release fired onChange more than once");

      mouse(method, "mousedown");
      mouse(method, "mouseup");
      mouse(method, "mousedown");
      ok(!menuEl(), "a second click did not close the list");

      mouse(method, "mousedown");
      mouse(method, "mouseup");
      mouse($("h1"), "mousedown");
      ok(!menuEl(), "a click elsewhere did not close the list");
    });

    await run("hover", async () => {
      Menu.set(method, { value: "telex" });
      mouse(method, "mousedown");
      mouse(method, "mouseup");
      await settle();
      const rows = list();
      // The rows carry a hover style of their own, for the pointer at rest.
      const hovered = getComputedStyle(rows[2]).backgroundColor;
      rows[1].dispatchEvent(new MouseEvent("mousemove", { bubbles: true, clientX: 30, clientY: 30 }));
      ok(
        [...document.styleSheets].flatMap((sheet) => [...sheet.cssRules]).some((rule) => /gk-opt:hover/.test(rule.selectorText || "")),
        "no .gk-opt:hover rule: a row cannot show the pointer at rest",
      );
      void hovered;
      // No button held: the pointer alone points at a row.
      rows[2].dispatchEvent(new MouseEvent("mousemove", { bubbles: true, clientX: 40, clientY: 40, buttons: 0 }));
      await settle();
      eq(activeRow(), rows[2], "moving the pointer over a row, with no button held, did not highlight it");
      key("Enter");
      ok(!menuEl(), "Enter did not close the list after a plain hover");
      eq(labelOf(method), "Simple Telex 1", "Enter took the row highlighted before the pointer moved, not the pointed one");
      eq(demo.changes.length, 1, "hover + Enter fired onChange more than once");

      Menu.set(method, { value: "telex" });
      mouse(method, "mousedown");
      mouse(method, "mouseup");
      await settle();
      eq(activeRow()?.getAttribute("aria-selected"), "true", "the open list does not highlight the current choice");
      ok(rows[0] !== activeRow(), "the pointer's row from the last open list was kept");
      mouse(list()[1], "mousedown");
      eq(activeRow(), list()[1], "pressing on a row did not highlight it before the release");
      mouse(list()[1], "mouseup");
      eq(labelOf(method), "VNI", "a press and release on one row did not take it");
    });

    await run("keys", async () => {
      Menu.set(method, { value: "telex" });
      mouse(method, "mousedown");
      mouse(method, "mouseup");
      await settle();
      const id = () => method.getAttribute("aria-activedescendant");
      key("ArrowDown");
      eq(id(), "gk-o-1", "ArrowDown");
      key("End");
      eq(id(), "gk-o-3", "End");
      key("Home");
      eq(id(), "gk-o-0", "Home");
      key("PageDown");
      eq(id(), "gk-o-3", "PageDown clamps to the last item");
      key("PageUp");
      eq(id(), "gk-o-0", "PageUp");
      key("ArrowUp");
      eq(id(), "gk-o-0", "ArrowUp stops at the first item");
      key("ArrowDown");
      key("ArrowDown");
      key("Enter");
      ok(!menuEl(), "Enter did not close the list");
      eq(labelOf(method), "Simple Telex 1", "Enter did not take the active item");
      ok(document.activeElement === method, "focus did not return after Enter");

      Menu.set(method, { value: "telex" });
      mouse(method, "mousedown");
      key(" ");
      eq(labelOf(method), "Telex", "Space did not take the current item");
      ok(!menuEl(), "Space did not close the list");

      mouse(method, "mousedown");
      mouse(method, "mouseup");
      const tab = key("Tab");
      ok(!menuEl(), "Tab did not close the list");
      ok(!tab.defaultPrevented, "Tab was swallowed instead of moving on");
    });

    await run("typeahead", async () => {
      // "viet" only finds "Việt Nam" when the marks are folded away; every
      // prefix of it still matches "Vienna" raw, so a broken fold stays put.
      const ta = $("#ta");
      Menu.set(ta, { value: "vienna" });
      mouse(ta, "mousedown");
      mouse(ta, "mouseup");
      await settle();
      for (const char of "viet") key(char);
      eq(rowLabel(), "Việt Nam", "typing 'viet' did not find 'Việt Nam'");
      key("Enter");
      ok(!menuEl(), "Enter did not close the list");
      eq(demo.changes.length, 1, "type-ahead + Enter fired onChange more than once");
      eq(demo.changes[0][1], "viet", "the typed choice was not taken");
    });

    await run("typeahead-rank", async () => {
      Menu.set(enc, { value: "unicode" });
      mouse(enc, "mousedown");
      mouse(enc, "mouseup");
      await settle();
      // 'c' is in TCVN3, in Unicode tổ hợp and starts CP1258: the word start wins.
      key("c");
      eq(rowLabel(), "CP1258", "typing 'c' did not reach 'CP1258' (a match inside a word beat a prefix)");
      for (const char of "p1") key(char);
      eq(rowLabel(), "CP1258", "each further letter did not keep the same word: 'cp1' left 'CP1258'");
      await sleep(800);
      for (const char of "uni") key(char);
      eq(rowLabel(), "Unicode", "typing a fresh word did not start the search again");
    });

    await run("change", async () => {
      Menu.set(enc, { value: "unicode" });
      mouse(enc, "mousedown");
      mouse(enc, "mouseup");
      await settle();
      key("Enter");
      eq(demo.changes.length, 0, "taking the value that was already set fired onChange");
      ok(!menuEl(), "taking the current value did not close the list");

      mouse(enc, "mousedown");
      mouse(enc, "mouseup");
      await settle();
      mouse(list()[1], "mousemove");
      mouse(list()[1], "mouseup");
      eq(demo.changes.length, 1, "a real change did not fire onChange exactly once");

      mouse(enc, "mousedown");
      key("Escape");
      eq(demo.changes.length, 1, "closing a list fired onChange");
    });

    await run("repaint", async () => {
      // A paint that rebuilds its section replaces the trigger node.
      const old = $("#ta");
      mouse(old, "mousedown");
      mouse(old, "mouseup");
      await settle();
      ok(menuEl(), "the list did not open before the rebuilt trigger");
      const fresh = old.cloneNode(true);
      old.replaceWith(fresh);
      Menu.attach(fresh, {
        label: "Chọn tên", value: "vienna", onChange: () => {},
        options: [{ value: "viet", label: "Việt Nam" }, { value: "vienna", label: "Vienna" }],
      });
      await settle();
      ok(menuEl(), "rebuilding the trigger closed the open list");
      ok(document.activeElement === fresh, "rebuilding the trigger lost the focus");
      eq(fresh.getAttribute("aria-expanded"), "true", "the rebuilt trigger does not say the list is open");
      key("Escape");
      await settle();
      ok(document.activeElement === fresh, "focus did not return to the rebuilt trigger");

      mouse(enc, "mousedown");
      mouse(enc, "mouseup");
      await settle();
      Menu.set(enc, { value: "cp1258" });
      lang.textContent = "tiếng Việt";
      await settle();
      ok(menuEl(), "a repaint closed the open list");
      ok(document.activeElement === enc, "a repaint lost the focus");
      eq(enc.getAttribute("aria-activedescendant"), "gk-o-4", "the open list did not follow the new value");
      eq(labelOf(enc), "CP1258", "the trigger did not follow the new value");
      eq(demo.changes.length, 0, "a repaint fired onChange");

      Menu.set(enc, { value: "unicode" });
      Menu.close();
      mouse(apps, "mousedown");
      await settle();
      const search = $("#gk-search");
      search.value = "saf";
      search.dispatchEvent(new Event("input", { bubbles: true }));
      await settle();
      Menu.set(apps, { options: demo.appOptions });
      await settle();
      ok(menuEl(), "re-setting the options closed the open list");
      ok(document.activeElement === $("#gk-search"), "re-setting the options lost the search field's focus");
      eq($("#gk-search").value, "saf", "re-setting the options wiped the search text");
    });

    await run("repaint-scroll", async () => {
      mouse(apps, "mousedown");
      await settle();
      const scroller = $("#gk-list");
      ok(scroller.scrollHeight > scroller.clientHeight, "the long list does not scroll");
      scroller.scrollTop = 1500;
      await settle();
      const kept = scroller.scrollTop;
      ok(kept > 1000, "the test could not scroll the list to " + kept);
      Menu.set(apps, {});
      await settle();
      eq($("#gk-list").scrollTop, kept, "a repaint threw the open list back to the top");
      Menu.set(apps, { options: demo.appOptions });
      await settle();
      eq($("#gk-list").scrollTop, kept, "a repaint that re-sent the options threw the list back to the top");
      // A command list repeats value: undefined on every paint; that is the
      // same statement as its stored null, and must not move the highlight.
      const scroller2 = $("#gk-list");
      const fifth = list()[5];
      fifth.scrollIntoView({ block: "nearest" });
      scroller2.scrollTop += 60;
      await settle();
      key("ArrowDown");
      const held = activeRow()?.dataset.i;
      ok(held && held !== "0", "the highlighted row was already back at the top");
      Menu.set(apps, { value: undefined });
      await settle();
      eq(activeRow()?.dataset.i, held, "repeating value: undefined during a repaint moved the highlight");
      eq($("#gk-list").scrollTop, scroller2.scrollTop, "repeating value: undefined during a repaint moved the scroll");
      key("Escape");
    });

    // 4. a command list works twice on the same value
    await run("command", async () => {
      const apps = $("#apps");
      Menu.set(apps, { value: null });
      eq(labelOf(apps), "Chọn ứng dụng", "a null value does not show the placeholder");
      mouse(apps, "mousedown");
      await settle();
      const search = $("#gk-search");
      search.value = "saf";
      search.dispatchEvent(new Event("input", { bubbles: true }));
      await settle();
      key("Enter");
      eq(demo.changes.length, 1, "the first pick did not report");
      eq(labelOf(apps), "Chọn ứng dụng", "the trigger kept the app's name instead of going back to its placeholder");
      mouse(apps, "mousedown");
      await settle();
      const again = $("#gk-search");
      again.value = "saf";
      again.dispatchEvent(new Event("input", { bubbles: true }));
      await settle();
      key("Enter");
      eq(demo.changes.length, 2, "the same app could not be picked twice");
      eq(JSON.stringify(demo.changes.map((row) => row[1])), '["app-0","app-0"]', "the second pick reported another app");
    });

    await run("buttons", async () => {
      Menu.set(enc, { value: "unicode" });
      mouse(enc, "mousedown");
      mouse(enc, "mouseup");
      await settle();
      list()[1].dispatchEvent(new MouseEvent("mouseup", { bubbles: true, button: 2 }));
      ok(menuEl(), "a right-button release on a row closed the list");
      eq(demo.changes.length, 0, "a right-button release on a row picked it");
      list()[1].dispatchEvent(new MouseEvent("mousedown", { bubbles: true, button: 2 }));
      eq(activeRow()?.querySelector(".gk-lbl").childNodes[0].nodeValue, "Unicode", "a right-button press moved the highlight");
      key("Escape");
    });

    await run("clamp", async () => {
      const original = enc.getAttribute("style");
      const width = document.documentElement.clientWidth;
      const height = document.documentElement.clientHeight;
      const corners = [[2, 2], [width - 40, 2], [2, height - 40], [width - 40, height - 40]];
      for (const [left, top] of corners) {
        enc.setAttribute("style", `position:fixed;left:${left}px;top:${top}px`);
        await settle();
        mouse(enc, "mousedown");
        await settle();
        ok(menuEl(), "the list did not open at " + left + "," + top);
        const box = menuEl().getBoundingClientRect();
        ok(box.left >= 7.5, "the list sticks out on the left at " + left);
        ok(box.right <= width - 7.5, "the list sticks out on the right at " + left);
        ok(box.top >= 7.5, "the list sticks out on the top at " + top);
        ok(box.bottom <= height - 7.5, "the list sticks out on the bottom at " + top);
        if (top === height - 40) {
          eq(menuEl().dataset.up, "1", "a list at the bottom did not flip up");
          ok(box.top < enc.getBoundingClientRect().top, "the flipped list is not above its trigger");
        }
        key("Escape");
        await settle();
      }
      if (original == null) enc.removeAttribute("style");
      else enc.setAttribute("style", original);
    });

    await run("align", async () => {
      Menu.set(short, { value: "m40" });
      short.setAttribute("style", "position:fixed;left:20px;top:180px");
      await settle();
      mouse(short, "mousedown", { x: 40, y: 200 });
      await settle();
      const box = $("#gk-list").getBoundingClientRect();
      const row = activeRow().getBoundingClientRect();
      const aim = Math.max(box.top + 20, Math.min(200, box.bottom - 24));
      ok($("#gk-list").scrollTop > 0, "the list did not scroll to the current item");
      ok(Math.abs(row.top + row.height / 2 - aim) < 80, "the current item is not near the pointer");
      key("Escape");
      short.removeAttribute("style");
      Menu.set(short, { value: "m0" });
    });

    await run("needroom", async () => {
      const height = document.documentElement.clientHeight;
      short.setAttribute("style", `position:fixed;left:20px;top:${height - 70}px`);
      await settle();
      mouse(short, "mousedown");
      await settle();
      ok(demo.rooms.length >= 1, "a list with no room on either side did not ask the panel for room");
      ok(demo.rooms[0] > 0, "the room asked for is not positive");
      const asked = demo.rooms[0];
      key("Escape");
      await settle();
      eq(demo.rooms.at(-1), -asked, "closing did not give the room back");
      eq(demo.room, 0, "the room was not given back in full");

      demo.reset();
      short.removeAttribute("style");
      Menu.set(method, { value: "telex" });
      mouse(method, "mousedown");
      mouse(method, "mouseup");
      await settle();
      eq(demo.rooms.length, 0, "a list with room still asked the panel to grow");
      key("Escape");
    });

    await run("needroom-amount", async () => {
      const height = document.documentElement.clientHeight;
      // 88 px below, the list 302: the panel has to grow by what is missing
      // below the trigger, not by what is missing on the taller side.
      short.setAttribute("style", `position:fixed;left:20px;top:${height - 88 - 30}px`);
      await settle();
      mouse(short, "mousedown");
      await settle();
      ok(demo.rooms.length >= 1, "no room was asked for");
      const want = Math.min(60 * 33 + 20, 360);
      ok(demo.rooms[0] > 88, "asked for " + demo.rooms[0] + " px, which does not put " + want + " px of list below the trigger");
      // And the list is really laid out in the room it asked for, in the same
      // task: nothing waits for a frame the web view may not draw.
      const list = $("#gk-list");
      ok(list.clientHeight >= Math.min(want, 200), "the list was " + list.clientHeight + " px tall after asking for room for " + want + " px");
      key("Escape");
      short.removeAttribute("style");
    });

    await run("search", async () => {
      mouse(apps, "mousedown");
      await settle();
      const search = $("#gk-search");
      ok(search, "the searchable list has no search field");
      ok(document.activeElement === search, "the search field did not take the focus");
      eq(list().length, 120, "the long list is not all there");
      eq($$("#gk-list .gk-ico").length, 120, "the long list has no icons");
      search.value = "saf";
      search.dispatchEvent(new Event("input", { bubbles: true }));
      await settle();
      const visible = list();
      ok(visible.length > 0 && visible.length < 120, "the search did not filter ('saf' left " + visible.length + ")");
      ok(visible.every((row) => row.textContent.toLowerCase().includes("saf")), "the search kept a row that does not match");
      const box = menuEl().getBoundingClientRect();
      ok(box.width <= document.documentElement.clientWidth - 15.5, "the searchable list is wider than the window");
      key("Enter");
      ok(!menuEl(), "Enter in the search did not close the list");
      eq(demo.changes.length, 1, "Enter in the search did not take exactly one choice");
      eq(demo.changes[0][1], "app-0", "Enter in the search took the wrong row");
      ok(document.activeElement === apps, "focus did not return to the trigger after the search");

      mouse(apps, "mousedown");
      await settle();
      const again = $("#gk-search");
      again.value = "zzz";
      again.dispatchEvent(new Event("input", { bubbles: true }));
      await settle();
      ok($(".gk-none"), "an empty search shows no 'Không tìm thấy'");
      key("Escape");
      ok(!menuEl(), "Escape in the search did not close the list");
      ok(document.activeElement === apps, "Escape in the search did not return the focus");
    });

    await run("tip-show", async () => {
      const a = $("#tip-a");
      const b = $("#tip-b");
      reset();
      pointer(a, "pointerover");
      await sleep(300);
      ok(!tipShown(), "the tip showed before 450 ms");
      await sleep(220);
      ok(tipShown(), "the tip did not show after 450 ms");
      eq(tip().textContent.trim(), "Đặt cách gõ riêng cho một ứng dụng", "the tip text");

      // The order the browser sends: leave the first control, then enter the
      // next. A check that skips the leave cannot see this break at all.
      pointer(a, "pointerout", { relatedTarget: b });
      pointer(b, "pointerover");
      await sleep(30);
      ok(tipShown(), "moving to the next tipped control did not show at once");
      eq(tip().textContent.trim().slice(0, 8), "Bật hoặc", "the tip did not follow the next control");
      pointer(b, "pointerout", { clientX: 10, clientY: 10 });
      ok(!tipShown(), "leaving the control did not hide the tip at once");

      b.focus();
      ok(tipShown(), "keyboard focus did not show the tip at once");
      b.blur();
    });

    await run("tip-hide", async () => {
      const a = $("#tip-a");
      const show = async () => {
        pointer(a, "pointerover");
        await sleep(520);
        ok(tipShown(), "the tip did not show");
      };
      reset();
      await show();
      key("Escape");
      ok(!tipShown(), "Escape did not hide the tip");

      await show();
      pointer(document.body, "pointerdown");
      ok(!tipShown(), "a press did not hide the tip");

      await show();
      pointer(a, "pointerout");
      ok(!tipShown(), "leaving did not hide the tip at once");
    });

    await run("tip-repaint", async () => {
      const a = $("#tip-a");
      pointer(a, "pointerover");
      await sleep(520);
      ok(tipShown(), "the tip did not show");
      const copy = a.cloneNode(true);
      a.replaceWith(copy);
      await settle();
      await sleep(60);
      ok(!tipShown(), "a tip stayed on screen after its control was rebuilt away");
    });

    await run("tip-next", async () => {
      const a = $("#tip-a");
      const b = $("#tip-b");
      const c = $("#tip-none");
      reset();
      await sleep(500);
      pointer(a, "pointerover");
      await sleep(520);
      ok(tipShown(), "the first tip did not show after its wait");
      // Exactly what the browser sends when the pointer crosses to the next
      // tipped control: the leave names the control entered.
      pointer(a, "pointerout", { relatedTarget: b });
      ok(tipShown(), "the tip went on the leave, before the next control was entered");
      pointer(b, "pointerover");
      await sleep(30);
      ok(tipShown(), "moving to the next tipped control did not show its tip at once");
      eq(tip().textContent.trim().slice(0, 8), "Bật hoặc", "the tip shown at once was not the next control's");
      // Leaving to a control with no tip: nothing stays behind.
      pointer(b, "pointerout", { relatedTarget: c });
      pointer(c, "pointerover");
      await sleep(30);
      ok(!tipShown(), "a tip stayed up when the pointer left for a control that has none");
    });

    await run("tip-sweep", async () => {
      const a = $("#tip-a");
      const b = $("#tip-b");
      reset();
      // From cold: no tip has been up for a while, so the first control's wait
      // is the full one.
      await sleep(500);
      // Across two controls faster than the wait: a pass, not a visit.
      pointer(a, "pointerover");
      await sleep(60);
      pointer(a, "pointerout");
      pointer(b, "pointerover");
      await sleep(120);
      ok(!tipShown(), "sweeping across controls showed a tip at once, though the first had shown nothing");
      await sleep(420);
      ok(tipShown(), "the tip did not show after the wait on the second control");
      pointer(b, "pointerout");
    });

    await run("tip-shape", async () => {
      const b = $("#tip-b");
      const width = document.documentElement.clientWidth;
      const height = document.documentElement.clientHeight;
      const style = b.getAttribute("style");
      reset();

      pointer(b, "pointerover");
      await sleep(520);
      ok(tipShown(), "the tip did not show");
      eq(tip().getAttribute("role"), "tooltip", "the tip has no tooltip role");
      ok((b.getAttribute("aria-describedby") || "").split(/\s+/).includes("gk-tip"), "aria-describedby does not name the tip");
      eq($("#gk-tip kbd")?.textContent, "⌥Z", "the key cap is not drawn");
      const css = getComputedStyle(tip());
      eq(css.maxWidth, "260px", "the tip is not capped at 260 px");
      eq(css.fontSize, "13px", "the tip text is not 13 px");
      eq(css.pointerEvents, "none", "the tip takes pointer events");
      const box = tip().getBoundingClientRect();
      const under = document.elementFromPoint(box.left + box.width / 2, box.top + box.height / 2);
      ok(!under || !under.closest("#gk-tip"), "the tip takes a click that should land on what is under it");

      pointer(b, "pointerout");
      ok(!tipShown(), "the tip did not hide when the pointer left");
      ok(!b.hasAttribute("aria-describedby"), "aria-describedby stayed after the tip hid");

      const titled = document.createElement("button");
      titled.id = "title-only";
      titled.className = "link";
      titled.setAttribute("title", "Một gợi ý hệ thống");
      titled.textContent = "title";
      $("main").append(titled);
      pointer(titled, "pointerover");
      await sleep(600);
      ok(!tipShown(), "a title attribute drew a tip");
      titled.remove();

      for (const [left, top] of [[2, 2], [width - 30, 2], [2, height - 30], [width - 30, height - 30]]) {
        b.setAttribute("style", `position:fixed;left:${left}px;top:${top}px`);
        await settle();
        pointer(b, "pointerover");
        await sleep(520);
        const box = tip().getBoundingClientRect();
        ok(box.left >= 7.5 && box.right <= width - 7.5, "the tip sticks out sideways at " + left + " (hidden " + (tipShown() ? "no" : "yes") + ", " + Math.round(box.left) + "-" + Math.round(box.right) + " of " + width + ")");
        ok(box.top >= 7.5 && box.bottom <= height - 7.5, "the tip sticks out vertically at " + top);
        if (top === height - 30) {
          const anchor = b.getBoundingClientRect();
          ok(box.bottom <= anchor.top - 7, "a tip at the bottom did not flip above (tip " + Math.round(box.top) + "-" + Math.round(box.bottom) + ", control top " + Math.round(anchor.top) + ")");
        }
        pointer(b, "pointerout");
      }
      if (style == null) b.removeAttribute("style");
      else b.setAttribute("style", style);

      pointer(b, "pointerdown", { pointerType: "touch" });
      await sleep(560);
      ok(tipShown(), "a long press on touch did not show the tip");
      pointer(b, "pointerup", { pointerType: "touch" });
      ok(!tipShown(), "lifting after a long press did not hide the tip");
      b.blur();
    });

    await run("motion", async () => {
      const reduce = matchMedia("(prefers-reduced-motion: reduce)").matches;
      mouse(enc, "mousedown");
      await settle();
      ok(menuEl(), "the list did not open for the motion check");
      pointer($("#tip-a"), "pointerover");
      await sleep(520);
      ok(tipShown(), "the tip did not show for the motion check");
      const css = getComputedStyle(menuEl());
      const tipCss = getComputedStyle(tip());
      const seconds = (value) => Math.max(...String(value).split(",").map((part) => parseFloat(part)));
      const menuMs = seconds(css.animationDuration);
      const tipMs = seconds(tipCss.animationDuration);
      if (reduce) {
        eq(css.animationName, "none", "reduced motion still animates the list");
        eq(tipCss.animationName, "none", "reduced motion still animates the tip");
      } else {
        ok(css.animationName.includes("gk-menu-in"), "the list has no opening motion: " + css.animationName);
        ok(tipCss.animationName.includes("gk-tip-in"), "the tip has no opening motion: " + tipCss.animationName);
        ok(menuMs >= 0.12 && menuMs <= 0.16, "the list moves in " + menuMs + "s, outside 120-160 ms");
        ok(tipMs >= 0.12 && tipMs <= 0.16, "the tip moves in " + tipMs + "s, outside 120-160 ms");
      }
      key("Escape");
    });

    // Last: Chrome can deliver a scroll event a beat after the scroll, and a
    // late one must not reach an earlier check.
    await run("scroll", async () => {
      mouse($("#scenc"), "mousedown");
      await settle();
      scroll($("#scroll-box"));
      await sleep(80);
      ok(!menuEl(), "scrolling the page did not close the list");

      mouse($("#scenc"), "mousedown");
      await settle();
      ok(menuEl(), "the list did not open again after a page scroll");
      scroll($("#gk-list"));
      await sleep(80);
      ok(menuEl(), "scrolling the list itself closed it");
      key("Escape");
      await settle();

      pointer($("#tip-a"), "pointerover");
      await sleep(520);
      ok(tipShown(), "the tip did not show before the scroll");
      scroll($("#scroll-box"));
      await sleep(80);
      ok(!tipShown(), "a scroll did not hide the tip");
    });
  } catch (error) {
    report(checks, String((error && (error.stack || error.message)) || error));
    return;
  }
  report(checks);
})();
