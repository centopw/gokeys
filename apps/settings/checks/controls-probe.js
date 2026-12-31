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
        // 12 px of screen clearance, the approved value, not merely inside.
        ok(box.left >= 11.5, "the list is not 12 px clear on the left at " + left);
        ok(box.right <= width - 11.5, "the list is not 12 px clear on the right at " + left);
        ok(box.top >= 11.5, "the list is not 12 px clear on the top at " + top);
        ok(box.bottom <= height - 11.5, "the list is not 12 px clear on the bottom at " + top);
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
        await sleep(900);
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
      await sleep(900);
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
      await sleep(900);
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
      await sleep(900);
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
        await sleep(900);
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

    /* ---- the guide's illustrations ------------------------------------- */
    // Mounted before the checks, the way setup.js mounts them: one host per
    // page, one controller each.
    const artHost = {
      typing: $("#art-typing"), behavior: $("#art-behavior"), permissions: $("#art-permissions"),
      ready: $("#art-ready"), support: $("#art-support"),
    };
    const arts = {
      typing: SetupArt.typing(artHost.typing),
      behavior: SetupArt.behavior(artHost.behavior, { modern_orthography: true, use_smart_switch_key: true, launch_at_login: true }),
      permissions: SetupArt.permissions(artHost.permissions, { granted: false }),
      ready: SetupArt.ready(artHost.ready, { vn: true }),
      support: SetupArt.support(artHost.support),
    };
    const artPage = Support.mount($("#support-page"));
    const artNames = ["typing", "behavior", "permissions", "ready", "support"];
    const reducedNow = () => matchMedia("(prefers-reduced-motion: reduce)").matches;
    // A beat for the style to settle; virtual time runs timers, not rAF frames.
    const frames = () => sleep(40);
    // Every animation under a host, after its own play().
    const artMotion = async (name) => {
      arts[name].play();
      await frames();
      return artHost[name].getAnimations({ subtree: true });
    };
    const secondsOf = (value) => String(value).split(",").map((part) => parseFloat(part));

    await run("art-pages", async () => {
      const want = {
        typing: ".cap", behavior: ".workspaces", permissions: ".vault", ready: ".monitorArt", support: ".reactions",
      };
      for (const name of artNames) {
        const host = artHost[name];
        eq(host.dataset.art, name, name + " is not marked with its own page");
        ok(host.querySelector(want[name]), name + " has no " + want[name]);
        if (name === "typing" || name === "support") {
          for (const img of host.querySelectorAll("img")) eq(img.getAttribute("alt"), "", name + " reads a keycap out");
        } else {
          const svg = host.querySelector("svg");
          ok(svg && svg.getAttribute("aria-hidden") === "true", name + " is read out by a screen reader");
        }
      }
      eq(artHost.typing.querySelectorAll(".cap").length, 4, "the typing page shows the wrong number of keys");
      eq(artHost.support.querySelectorAll(".cap").length, 3, "the support page shows the wrong number of keys");
      eq(artHost.behavior.querySelector(".workspaces").dataset.modern, "true", "behavior art ignores its settings");
      eq(artHost.permissions.querySelector(".vault").dataset.unlocked, "false", "permissions art ignores its state");
    });

    await run("art-motion", async () => {
      // No keyframe set belongs to two pages: that is what "each page has its
      // own motion" means, and a copy of one page's animation in another shows
      // up here as a shared name.
      const owner = new Map();
      for (const name of artNames) {
        const animations = await artMotion(name);
        if (reducedNow()) {
          eq(animations.length, 0, name + " still animates with reduced motion");
          continue;
        }
        ok(animations.length > 0, name + " has no motion of its own");
        // An animation that never starts is not motion.
        ok(animations.some((a) => a.playState === "running"), name + " starts nothing it can be seen to play");
        for (const animation of animations) {
          const held = owner.get(animation.animationName);
          ok(!held || held === name, animation.animationName + " is the motion of both " + held + " and " + name);
          owner.set(animation.animationName, name);
        }
      }
      // Under reduced motion the end state is still the whole picture.
      const caps = [...artHost.typing.querySelectorAll(".cap")];
      eq(caps.length, 4, "the end state lost the keys");
      for (const cap of caps) {
        ok(getComputedStyle(cap).transform !== "none", "a key is off its seat in the end state");
        ok(Number(getComputedStyle(cap).opacity) > 0, "a key is invisible in the end state");
      }
      eq(getComputedStyle(artHost.support.querySelector(".shine")).opacity, "0", "a reaction shows with nothing chosen");
      // The three sparks arrive one beat apart, not together. The delays only
      // exist while the answer is lit, so the GitHub row takes the focus first.
      if (!reducedNow()) {
        const star = $("#support-page .supportLink");
        star.focus();
        await sleep(40);
        const sparks = [...artHost.support.querySelectorAll(".shine path")];
        ok(sparks.length >= 3, "the sparks are gone");
        eq(Math.round(parseFloat(getComputedStyle(sparks[0]).animationDelay) * 1000), 0, "the first spark waits");
        eq(Math.round(parseFloat(getComputedStyle(sparks[1]).animationDelay) * 1000), 35, "the second spark is not a beat behind");
        eq(Math.round(parseFloat(getComputedStyle(sparks[2]).animationDelay) * 1000), 70, "the third spark is not two beats behind");
        star.blur();
        const bubble = $("#support-page").querySelector('.supportLink[data-kind="bubble"]');
        bubble.focus();
        await sleep(40);
        const dots = [...artHost.support.querySelectorAll(".typingDots circle")];
        eq(Math.round(parseFloat(getComputedStyle(dots[1]).animationDelay) * 1000), 35, "the dots start together");
        bubble.blur();
      }
    });

    await run("art-props", async () => {
      const allowed = new Set(["offset", "computedOffset", "easing", "composite", "transform", "opacity"]);
      const durations = new Set();
      const delays = [];
      for (const name of artNames) {
        for (const animation of await artMotion(name)) {
          for (const keyframe of animation.effect.getKeyframes()) {
            for (const property of Object.keys(keyframe)) {
              ok(allowed.has(property), name + " animates " + property + ", not a transform or an opacity");
            }
          }
          const timing = animation.effect.getTiming();
          durations.add(Math.round(timing.duration));
          delays.push(Math.round(timing.delay));
        }
      }
      for (const duration of durations) {
        ok([140, 240, 300].includes(duration), "a page moves in " + duration + " ms, not a --gk token");
      }
      for (const delay of delays) {
        ok(delay >= 0 && delay % 35 === 0, "a page starts at " + delay + " ms, not a --gk-stagger step");
      }
      eq(getComputedStyle(document.documentElement).getPropertyValue("--gk-stagger").trim(), "35ms",
        "the stagger token is not the one the stylesheet reads");
    });

    await run("art-wake", async () => {
      // play() is the page arriving again: the same picture, moving again.
      const before = artHost.ready.querySelector(".screenOn");
      const first = artHost.ready.getAnimations({ subtree: true }).length;
      arts.ready.play();
      await frames();
      const after = artHost.ready.querySelector(".screenOn");
      ok(after && after !== before, "play() did not build the page again");
      if (reducedNow()) eq(artHost.ready.getAnimations({ subtree: true }).length, 0, "reduced motion animates a replay");
      else ok(artHost.ready.getAnimations({ subtree: true }).length > 0, "play() did not start the page's motion");
      eq(first >= 0, true, "no motion to begin with");
      arts.ready.stop();
      eq(artHost.ready.childElementCount, 0, "stop() left the page in the document");
      arts.ready.play();
      await frames();
      ok(artHost.ready.querySelector(".monitorArt"), "play() after stop() did not rebuild the page");
    });

    await run("art-focus", async () => {
      // The try-typing field has one indicator: the accent underline under it.
      // The guide's ring must not add a box round a text field.
      const field = $("#art-field");
      field.focus();
      const fcss = getComputedStyle(field);
      eq(fcss.outlineStyle, "none", "the field gets an outline from the guide's ring");
      eq(fcss.boxShadow.includes("3px"), false, "the field gets the ring's halo");
      field.blur();
      // A row of the guide is a real target, and carries the one ring.
      const rows = [...$("#support-page").querySelectorAll(".supportLink")];
      ok(rows.length >= 2, "the support page has no rows");
      for (const row of rows) {
        ok(row.getBoundingClientRect().height >= 44, "a support row is shorter than a 44 px target");
        ok(parseFloat(getComputedStyle(row).borderTopLeftRadius) > 0, "a support row's ring has square corners");
      }
      rows[0].focus();
      const rcss = getComputedStyle(rows[0]);
      eq(rcss.outlineWidth, "2px", "the ring is not the approved 2 px");
      eq(rcss.outlineOffset, "2px", "the ring is not 2 px clear of the control");
      ok(rcss.boxShadow !== "none", "the ring has no soft halo");
      rows[0].blur();
      // A button that draws a 34 px face gets the ring on the face, not on the
      // taller target around it.
      const shortcut = $("#art-hotkey");
      shortcut.focus();
      const face = shortcut.querySelector(".keyFace");
      eq(getComputedStyle(shortcut).outlineStyle, "none", "the ring is on the shortcut's whole target");
      eq(getComputedStyle(face).outlineWidth, "2px", "the shortcut's face carries no ring");
      ok(getComputedStyle(face).boxShadow !== "none", "the shortcut's face has no halo");
      ok(Math.round(face.getBoundingClientRect().height) < Math.round(shortcut.getBoundingClientRect().height),
        "the face is as tall as the target, so the ring proves nothing");
      shortcut.blur();
      // A switch is not a text field: it keeps the ring and the halo.
      const toggle = $("#art-switch");
      toggle.focus();
      const scss = getComputedStyle(toggle);
      eq(scss.outlineWidth, "2px", "the switch has no ring");
      eq(scss.outlineOffset, "2px", "the switch's ring is not 2 px clear");
      ok(scss.boxShadow !== "none", "the switch lost its halo");
      ok(scss.appearance === "none", "the switch is the platform's own, so the ring proves nothing");
      toggle.blur();
      // A text picker keeps its 44 px target and rings its label instead.
      const tone = $("#art-tone");
      tone.focus();
      const tcss = getComputedStyle(tone);
      const ring = getComputedStyle(tone, "::before");
      eq(tcss.outlineStyle, "none", "the picker's whole 44 px target carries the ring");
      ok(Number.parseFloat(tcss.height) >= 44 - 0.5, "the picker lost its 44 px target");
      eq(ring.content, "\"\"", "the picker draws no ring on its label");
      eq(ring.borderTopWidth, "2px", "the label's ring is not the approved 2 px");
      ok(ring.boxShadow !== "none", "the label's ring has no halo");
      ok(Number.parseFloat(ring.height) < Number.parseFloat(tcss.height), "the label's ring is as tall as the target");
      tone.blur();
    });

    await run("art-update", async () => {
      // The art follows a setting where it stands: the same nodes stay, so the
      // transitions in setup.css can run.
      const host = artHost.behavior;
      const mark = host.querySelector(".accentMark");
      const art = host.querySelector("svg.art");
      eq(art.dataset.modern, "true", "the mount arguments did not reach the art");
      eq(art.dataset.memory, "true", "the mount arguments did not reach the art");
      arts.behavior.update({ modern_orthography: false, use_smart_switch_key: false, launch_at_login: false });
      eq(host.querySelector(".accentMark"), mark, "update() replaced the accent instead of moving it");
      eq(host.querySelector("svg.art"), art, "update() rebuilt the behavior art");
      eq(art.dataset.modern, "false", "the placement change did not reach the art");
      eq(art.dataset.memory, "false", "the memory change did not reach the art");
      eq(art.dataset.power, "false", "the startup change did not reach the art");
      eq(art.querySelector("#otherWord").textContent, "Hòa", "the rear window still shows the old word");
      eq(art.querySelector("#otherMode").textContent, "V", "the rear window still shows the old mode");
      // The word answers the placement on its own: modern spelling, memory off.
      arts.behavior.update({ modern_orthography: true });
      eq(art.querySelector("#otherWord").textContent, "Hoà", "the modern placement did not change the rear window's word");
      // play() draws with the newest values, not the ones given at mount.
      arts.behavior.play();
      const drawn = host.querySelector("svg.art");
      eq(drawn.dataset.modern, "true", "play() drew the values captured at mount");
      eq(drawn.querySelector("#otherWord").textContent, "Hoà", "play() drew the mount-time word");
      // Permission arrives: the lock opens where it stands.
      const vault = artHost.permissions.querySelector("svg.art");
      const shackle = artHost.permissions.querySelector(".shackle");
      eq(vault.dataset.unlocked, "false", "the vault starts unlocked");
      arts.permissions.update({ granted: true, monitor: true });
      eq(artHost.permissions.querySelector("svg.art"), vault, "update() rebuilt the lock");
      eq(artHost.permissions.querySelector(".shackle"), shackle, "update() replaced the shackle instead of lifting it");
      eq(vault.dataset.unlocked, "true", "the grant did not reach the lock");
      eq(vault.dataset.monitor, "true", "the monitor permission did not reach the seal");
      eq(artHost.permissions.querySelectorAll(".sealGlyph").length, 1, "the seal glyph was duplicated");
      // Every side of the permission picture is what a fresh build draws: the
      // lock and the seal change together, so no pair can leave a mixed picture.
      const fresh = document.createElement("div");
      const picture = (svg) =>
        JSON.stringify({
          unlocked: svg.dataset.unlocked ?? null,
          monitor: svg.dataset.monitor ?? null,
          // Whitespace between elements is not part of the picture.
          body: svg.innerHTML.replace(/>\s+</g, "><").replace(/\s+/g, " "),
        });
      const compare = (granted, monitor, seen) => {
        arts.permissions.update({ granted, monitor });
        fresh.replaceChildren();
        SetupArt.permissions(fresh, { granted, monitor });
        eq(
          picture(artHost.permissions.querySelector("svg.art")),
          picture(fresh.querySelector("svg.art")),
          `update(${JSON.stringify({ granted, monitor })}) differs from a fresh build (${seen})`,
        );
      };
      compare(false, false, "before the grant");
      compare(false, true, "monitor, still locked");
      compare(true, false, "granted, accessibility");
      compare(true, true, "granted, monitor");
      // Language: the loupe's letter follows.
      arts.ready.update({ vn: false });
      eq(artHost.ready.querySelector(".modeGlyph").textContent, "E", "the language change did not reach the loupe");
      // Typing style: a new method is new keys, so this page is drawn again.
      const labels = (host) => [...host.querySelectorAll(".cap")].map((cap) => cap.dataset.cap);
      const telex = labels(artHost.typing).join(",");
      ok(telex.includes("s"), "the Telex keys are not the Telex ones: " + telex);
      arts.typing.update({ method: "vni" });
      eq(artHost.typing.dataset.art, "typing", "the update lost the page's mark");
      const vni = labels(artHost.typing).join(",");
      ok(vni !== telex, "the typing art still shows the old method's keys: " + vni);
      ok(vni.includes("6") && vni.includes("1"), "VNI keys are not on the keys: " + vni);
      arts.typing.play();
      eq(labels(artHost.typing).join(","), vni, "play() drew the mount-time method");
      // A pushed view arrives many times a second and usually carries nothing
      // this page draws. An unchanged update must not touch a single node.
      const capBefore = artHost.typing.querySelector(".cap");
      const marksBefore = artHost.typing.getAnimations({ subtree: true }).length;
      arts.typing.update({ method: "vni" });
      eq(artHost.typing.querySelector(".cap"), capBefore, "an unchanged update drew the keys again");
      eq(artHost.typing.getAnimations({ subtree: true }).length >= marksBefore, true, "the keys lost their motion");
      const svgBefore = artHost.behavior.querySelector("svg.art");
      arts.behavior.update({ modern_orthography: true, use_smart_switch_key: false, launch_at_login: false });
      eq(artHost.behavior.querySelector("svg.art"), svgBefore, "an unchanged update redrew the behavior art");
      arts.support.play();
      const supportBefore = artHost.support.querySelector("svg.art");
      arts.support.update({ keys_seen: 42 });
      eq(artHost.support.querySelector("svg.art"), supportBefore, "an update redrew the support art");
    });

    /* ---- the support page ---------------------------------------------- */
    // Every support check starts on the list: a previous one may have left the
    // code view open.
    const toList = async () => {
      if (artPage.inQr()) {
        artPage.back();
        await frames();
      }
    };
    await run("support-list", async () => {
      await toList();
      eq(artHost.support.querySelectorAll(".shine, .typingDots, .hearts").length, 3, "the three reactions are not drawn");
      const page = $("#support-page");
      const kinds = [...page.querySelectorAll(".supportLink")].map((row) => row.dataset.kind);
      eq(kinds.join(","), "star,bubble,cup", "the three ways to help are not listed");
      eq(page.querySelectorAll("img, .matrix, .bankSample").length, 0, "the list shows a payment image");
      eq(page.querySelectorAll(".supportBank").length, 0, "the list shows the account before the cup is chosen");
      // Money goes to this number: a typo must fail here.
      eq(JSON.stringify(Support.DETAILS), JSON.stringify({ bank: "MB Bank", account: "995993979" }), "the bank details changed");
      // The copy beside the art names the page, in Vietnamese.
      ok(page.textContent.includes("Ủng hộ goKeys"), "the page does not name itself");
    });

    await run("support-open", async () => {
      const calls = [];
      window.__TAURI__ = { core: { invoke: (command, args) => { calls.push([command, args && args.url]); return Promise.resolve(); } } };
      try {
        const [github, feedback] = [...$("#support-page").querySelectorAll(".supportLink")];
        github.click();
        feedback.click();
        await sleep(20);
        eq(JSON.stringify(calls), JSON.stringify([["open_link", "https://github.com/centopw/gokeys"],
          ["open_link", "https://github.com/centopw/gokeys/issues/new"]]),
          "a row did not ask the app to open its page");
      } finally {
        delete window.__TAURI__;
      }
    });

    await run("support-qr", async () => {
      await toList();
      const page = $("#support-page");
      const cup = page.querySelector('.supportLink[data-kind="cup"]');
      ok(cup, "the coffee row is gone with real bank details");
      eq(cup.tagName, "BUTTON", "the coffee row is not a control");
      cup.click();
      await frames();
      const view = page.querySelector('[data-view="qr"]');
      ok(view, "the coffee row did not open the code");
      const heading = view.querySelector("h1");
      ok(heading && document.activeElement === heading, "opening the code did not move the focus to its title");
      const figure = view.querySelector("figure.bankSample[data-qr]");
      const matrix = figure && figure.querySelector("div.matrix");
      const img = matrix && matrix.querySelector("img");
      ok(figure && matrix && img, "the card, the word mark or the code is missing");
      // The code the app ships: a reader checked it, so the file must be that
      // exact one, and it must really be loaded before its size means anything.
      eq((img.getAttribute("src") || "").endsWith("vietqr.svg"), true, "the code is not vietqr.svg");
      eq(img.getAttribute("alt"), "Mã VietQR của goKeys: MB Bank, số tài khoản 995993979", "the code's description changed");
      // A busy machine takes longer than two frames to read the file.
      for (let i = 0; i < 50 && !img.complete; i += 1) await sleep(100);
      ok(img.complete && img.naturalWidth > 0, "the code image did not load");
      // The demo page is longer than the window: bring the code into it before
      // reading a size or a hit test.
      img.scrollIntoView({ block: "center" });
      await frames();
      const width = img.getBoundingClientRect().width;
      ok(width >= 196, "the code is " + Math.round(width) + " px wide, under 196");
      // A transparent card over a dark surface is a code that does not scan.
      eq(getComputedStyle(matrix).backgroundColor, "rgb(255, 255, 255)", "the code's card is not opaque white");
      // Nothing moves on it or over it: a code caught mid-transition scans as
      // a different code.
      eq(view.getAnimations({ subtree: true }).filter((each) => each.playState === "running").length, 0,
        "something animates on or over the code");
      const box = img.getBoundingClientRect();
      const hit = document.elementFromPoint(box.left + box.width / 2, box.top + box.height / 2);
      eq(hit, img, "something covers the code");
      eq(view.querySelector(".supportBank")?.firstElementChild.textContent.replace(/\s+/g, " ").trim(),
        "MB Bank · 995993979", "the bank line under the code is wrong");
    });

    await run("support-back", async () => {
      await toList();
      const page = $("#support-page");
      page.querySelector('[data-kind="cup"]').click();
      await frames();
      ok(artPage.inQr(), "the coffee row did not open the code");
      artPage.back();
      await frames();
      ok(!artPage.inQr(), "the way back did not leave the code");
      const cup = page.querySelector('[data-kind="cup"]');
      ok(cup, "the way back did not restore the list");
      eq(document.activeElement, cup, "the way back did not focus the coffee row");
    });

    await run("support-copy", async () => {
      await toList();
      const page = $("#support-page");
      page.querySelector('[data-kind="cup"]').click();
      await frames();
      const copy = page.querySelector("#copy-account");
      ok(copy, "the code view has no copy button");
      const calls = [];
      window.__TAURI__ = { core: { invoke: (command, args) => { calls.push([command, args && args.text]); return Promise.resolve(); } } };
      try {
        copy.click();
        await sleep(20);
        eq(JSON.stringify(calls), JSON.stringify([["clipboard_write", "995993979"]]), "the copy button copied something else");
        ok(copy.textContent.includes("Đã sao chép"), "the copy button did not say it copied");
      } finally {
        delete window.__TAURI__;
      }
    });

    await run("support-empty", async () => {
      // The one constant decides: filled, the method opens its code; emptied,
      // neither the row, the view nor its block is on the page.
      const real = { ...Support.DETAILS };
      Object.assign(Support.DETAILS, { bank: "", account: "" });
      artPage.play();
      await frames();
      const page = $("#support-page");
      eq([...page.querySelectorAll(".supportLink")].map((row) => row.dataset.kind).join(","), "star,bubble",
        "emptying the constant left the coffee method on the page");
      eq(page.querySelectorAll(".supportBank, [data-qr], [data-view=qr]").length, 0,
        "emptying the constant left the code or its details behind");
      Object.assign(Support.DETAILS, real);
      // A cleared constant also left the code view; restoring the details must
      // land back on the list, where the method is a row again.
      artPage.back();
      await frames();
      eq(page.querySelectorAll('[data-kind="cup"]').length, 1, "the coffee method did not come back");
    });

    await run("support-reaction", async () => {
      const page = $("#support-page");
      const rows = [...page.querySelectorAll(".supportLink")];
      // Virtual time runs delays, not frames: a transition is read at its end.
      const settle = (element) => { for (const animation of element.getAnimations()) animation.finish(); };
      const opacity = (selector) => getComputedStyle(artHost.support.querySelector(selector)).opacity;
      const reach = (selector) => {
        const element = artHost.support.querySelector(selector);
        settle(element);
        return getComputedStyle(element).opacity;
      };
      rows[0].focus();
      await sleep(60);
      eq(reach(".shine"), "1", "GitHub does not get its sparks");
      eq(reach(".typingDots"), "0", "GitHub got the feedback reaction too");
      rows[1].focus();
      await sleep(60);
      eq(reach(".typingDots"), "1", "feedback does not get its typing dots");
      eq(reach(".shine"), "0", "the GitHub sparks stayed on");
      rows[1].blur();
      await sleep(60);
      eq(opacity(".typingDots") === "0" || reach(".typingDots") === "0", true, "the feedback dots stayed after the row lost the focus");
    });

    /* ---- the approved sizes and clearance -------------------------------- */
    await run("menu-size", async () => {
      // The page was scrolled by an earlier check's focus; put the trigger back
      // on screen before pressing it.
      scrollTo(0, 0);
      await sleep(20);
      Menu.set(enc, { value: "unicode" });
      mouse(enc, "mousedown");
      await settle();
      const menu = menuEl();
      ok(menu, "the list did not open for the size check " + JSON.stringify({
        open: enc.getAttribute("aria-expanded"), scroll: Math.round(scrollY),
        top: Math.round(enc.getBoundingClientRect().top), h: Math.round(enc.getBoundingClientRect().height),
        body: document.body.className,
      }));
      const css = getComputedStyle(menu);
      eq(css.paddingTop, "8px", "the popup's own padding is not the approved 8 px");
      eq(css.borderTopLeftRadius, "15px", "the popup's corner is not 15 px");
      const [first, second] = list();
      const option = getComputedStyle(first);
      ok(parseFloat(option.minHeight) >= 44, "an option is shorter than a 44 px target");
      eq(option.paddingLeft, "10px", "an option's inline padding is not 10 px");
      eq(Math.round(second.getBoundingClientRect().top - first.getBoundingClientRect().bottom), 4, "options are not 4 px apart");
      const face = enc.getBoundingClientRect();
      const box = menu.getBoundingClientRect();
      eq(Math.round(box.top - face.bottom), 12, "the popup is not 12 px from its face " + JSON.stringify({ boxTop: Math.round(box.top), faceBottom: Math.round(face.bottom), up: menu.dataset.up, scroll: Math.round(scrollY) }));
      ok(box.left >= 12 - 0.5 && innerWidth - box.right >= 12 - 0.5, "the popup is not 12 px clear of the window");
      await sleep(200);
      eq(getComputedStyle(menu).opacity, "1", "the open list is not drawn");
      // A scroll event that reports no movement is a left-over, not the person:
      // it must not shut a list nobody has scrolled away from.
      document.dispatchEvent(new Event("scroll"));
      await sleep(30);
      ok(menuEl(), "a scroll event that moved nothing closed the list");
      // A real scroll still closes it.
      scroll($("#scroll-box"));
      await sleep(30);
      ok(!menuEl(), "a real scroll did not close the list");
    });

    await run("motion", async () => {
      const reduce = matchMedia("(prefers-reduced-motion: reduce)").matches;
      mouse(enc, "mousedown");
      await settle();
      ok(menuEl(), "the list did not open for the motion check");
      pointer($("#tip-a"), "pointerover");
      await sleep(900);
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
      await sleep(900);
      ok(tipShown(), "the tip did not show before the scroll");
      // A scroll event that moved nothing is a left-over, not the person.
      document.dispatchEvent(new Event("scroll"));
      await sleep(30);
      ok(tipShown(), "a scroll event that moved nothing hid the tip");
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
