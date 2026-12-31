/* goKeys' own dropdown and tooltip. The window and the menu-bar panel draw
 * their own listbox and their own tip, so both feel the same on every platform
 * (Mac now, Windows and Linux later). No OS menu, no system tooltip.
 *
 *   Menu.attach(button, {label, options, value, onChange, text, search, needRoom})
 *     button    a <button> showing the current choice: .pick (the blue word),
 *               .gk-box (the panel's box), or plain text.
 *     label     the field's name; the button's accessible name becomes
 *               "Bảng mã: Unicode" and follows the choice.
 *     options   [{value, label, detail?, group?, icon?}]; detail is the small
 *               second line (--mut), icon a data URL for long searchable lists.
 *     value     the choice now; onChange(value, option) fires once per real change.
 *     text      optional (option) => string for the button itself, when the
 *               sentence wants its own wording ("tiếng Việt").
 *     search    true: a search field on top, for long lists.
 *     needRoom(px)  px more room needed (the panel grows); -px on close.
 *   Menu.set(button, {value, options, …})  a repaint: an open list stays open
 *     and keeps the focus; onChange does not fire.
 *   Menu.close()  close whatever is open.
 *
 *   Tip  driven by data-tip="…" (and data-tip-key="⌥Z"), delegated, so nodes
 *   added later are covered. The title attribute is never read.
 */
(() => {
  "use strict";
  const doc = document;
  // The approved popup: 12 px from its face and 12 px of screen clearance;
  // a tip keeps its 8 px and may sit closer to the window's edge.
  const EDGE = 12;
  const GAP = 12;
  const TIP_EDGE = 8;
  const TIP_WAIT = 450;

  /* Vietnamese labels are matched with and without their marks: "viet" has to
   * find "Tiếng Việt". */
  const fold = (text) =>
    String(text ?? "")
      .toLowerCase()
      .replace(/đ/g, "d")
      .normalize("NFD")
      .replace(/[\u0300-\u036f]/g, "");

  const clamp = (n, low, high) => Math.max(low, Math.min(n, high));

  const viewWidth = () => doc.documentElement.clientWidth || innerWidth;
  const viewHeight = () => doc.documentElement.clientHeight || innerHeight;

  const menus = new WeakMap();
  // A trigger's name across a repaint: its id, or a data-key for lists of rows.
  const keyOf = (element) => element.id || element.getAttribute("data-key") || "";
  let openMenu = null;
  let lastPointerY = 0;

  function normalize(options) {
    return (options || [])
      .filter(Boolean)
      .map((option) =>
        Array.isArray(option)
          ? { value: option[0], label: String(option[1]) }
          : typeof option === "string" || typeof option === "number"
            ? { value: option, label: String(option) }
            : { ...option },
      );
  }

  function currentOption(state) {
    return state.options.find((option) => option.value === state.value);
  }

  /* The button says the choice; the accessible name says the field and the
   * choice, so a screen reader hears "Bảng mã: Unicode". */
  function paintButton(state) {
    const option = currentOption(state);
    const config = state.config;
    const text = option
      ? config.text
        ? config.text(option)
        : option.label
      : config.placeholder || "";
    const slot = state.button.querySelector("[data-menu-text]");
    if (slot) slot.textContent = text;
    else if (text && state.button.childElementCount === 0) state.button.textContent = text;
    if (config.label) {
      state.button.setAttribute(
        "aria-label",
        option ? config.label + ": " + option.label : config.label,
      );
    }
    state.button.setAttribute("aria-expanded", state.open ? "true" : "false");
    state.button.toggleAttribute("data-empty", !option);
  }

  function attach(button, config) {
    if (!button || button.nodeType !== 1) return button;
    let state = menus.get(button);
    // A repaint that rebuilds the trigger (innerHTML) makes a new node with the
    // same id: the list that was open moves onto it instead of dying with it.
    const key = keyOf(button);
    if (!state && key && openMenu && openMenu.button !== button && keyOf(openMenu.button) === key) {
      state = openMenu;
      adopt(state, button);
    }
    if (!state) {
      state = { button, config: {}, options: [], value: undefined, open: false, grown: 0 };
      menus.set(button, state);
      button.setAttribute("aria-haspopup", "listbox");
      button.setAttribute("aria-expanded", "false");
      if (button.tagName === "BUTTON" && !button.getAttribute("type")) button.type = "button";
      button.addEventListener("mousedown", (event) => onButtonDown(event, state));
      button.addEventListener("keydown", (event) => onButtonKey(event, state));
    }
    update(state, config || {});
    return button;
  }

  function adopt(state, button) {
    menus.set(button, state);
    state.button = button;
    button.setAttribute("aria-haspopup", "listbox");
    button.setAttribute("aria-expanded", "true");
    button.setAttribute("aria-controls", "gk-list");
    button.addEventListener("mousedown", (event) => onButtonDown(event, state));
    button.addEventListener("keydown", (event) => onButtonKey(event, state));
    if (!state.search) button.focus({ preventScroll: true });
    place(state);
  }

  function set(button, config) {
    const state = menus.get(button);
    if (!state) return attach(button, config);
    update(state, config || {});
    return button;
  }

  function update(state, config) {
    if (state.open && !state.button.isConnected) close(state, { focus: false });
    Object.assign(state.config, config);
    if (config.options) state.options = normalize(config.options);
    // "value" being present is the statement, not its being set: a command list
    // that picks and resets sends value: null (or undefined) to show its
    // placeholder again and stay ready for the same choice twice.
    const stated = "value" in config;
    // undefined and null are the same statement — "nothing chosen" — so the
    // highlight must not jump when a command list repeats it on every paint.
    const statedValue = stated ? (config.value ?? null) : state.value;
    const moved = stated && statedValue !== state.value;
    if (stated) state.value = statedValue;
    paintButton(state);
    if (!state.open) return;
    // A repaint keeps the list open, its scroll and the focus where they are;
    // the highlight moves only when the stored value itself changed.
    if (moved) state.activeValue = state.value;
    const wasSearch = doc.activeElement === state.button;
    const scroll = state.list.scrollTop;
    render(state, state.search ? state.search.value : "");
    place(state);
    state.list.scrollTop = scroll;
    paintActive(state, { reveal: false });
    if (wasSearch) state.button.focus({ preventScroll: true });
  }

  function onButtonDown(event, state) {
    if (event.button !== 0) return;
    event.preventDefault();
    lastPointerY = event.clientY;
    if (state.open) {
      close(state, { focus: true });
      return;
    }
    open(state, "mouse");
  }

  function onButtonKey(event, state) {
    if (event.defaultPrevented) return; // the open list already took this one
    if (state.open) return; // an open list handles its own keys
    const key = event.key;
    if (key !== "Enter" && key !== " " && key !== "ArrowDown" && key !== "ArrowUp") return;
    event.preventDefault();
    open(state, "key", key === "ArrowUp" ? "last" : key === "ArrowDown" ? "next" : "current");
  }

  function build(state) {
    const menu = doc.createElement("div");
    menu.className = "gk-menu";
    menu.id = "gk-menu";
    menu.setAttribute("data-menu", "");

    if (state.config.search) {
      const bar = doc.createElement("div");
      bar.className = "gk-search";
      const input = doc.createElement("input");
      input.type = "search";
      input.id = "gk-search";
      input.autocomplete = "off";
      input.spellcheck = false;
      input.setAttribute("aria-label", "Tìm");
      input.setAttribute("aria-controls", "gk-list");
      input.placeholder = "Tìm";
      input.addEventListener("input", () => {
        render(state, input.value);
        paintActive(state);
      });
      bar.append(input);
      menu.append(bar);
      state.search = input;
    } else {
      state.search = null;
    }

    const list = doc.createElement("div");
    list.className = "gk-list";
    list.id = "gk-list";
    list.setAttribute("role", "listbox");
    list.addEventListener("mousedown", (event) => {
      if (event.button !== 0) return;
      const row = event.target.closest?.(".gk-opt");
      if (!row) return;
      event.preventDefault();
      state.activeValue = state.options[Number(row.dataset.i)].value;
      paintActive(state);
    });
    menu.append(list);

    state.menu = menu;
    state.list = list;
    render(state, "");
    return menu;
  }

  function rowFor(option, index, chosen) {
    const row = doc.createElement("div");
    row.className = "gk-opt";
    row.id = "gk-o-" + index;
    row.dataset.i = String(index);
    row.dataset.value = String(option.value);
    row.setAttribute("role", "option");
    row.setAttribute("aria-selected", option.value === chosen ? "true" : "false");
    if (option.icon) {
      const icon = doc.createElement("img");
      icon.className = "gk-ico";
      icon.src = option.icon;
      icon.alt = "";
      icon.width = 16;
      icon.height = 16;
      row.append(icon);
    }
    const label = doc.createElement("span");
    label.className = "gk-lbl";
    label.textContent = option.label;
    if (option.detail) {
      const detail = doc.createElement("small");
      detail.textContent = option.detail;
      label.append(detail);
    }
    row.append(label);
    const tick = doc.createElement("span");
    tick.className = "gk-tick";
    tick.setAttribute("aria-hidden", "true");
    row.append(tick);
    return row;
  }

  function render(state, query) {
    const list = state.list;
    const chosen = state.value;
    const needle = fold(String(query ?? "").trim());
    list.replaceChildren();
    let group = null;
    state.options.forEach((option, index) => {
      if (needle) {
        const hay = fold(option.label) + " " + fold(option.detail || "");
        if (!hay.includes(needle)) return;
      }
      if (option.group && option.group !== group) {
        group = option.group;
        const heading = doc.createElement("div");
        heading.className = "gk-grp";
        heading.setAttribute("role", "presentation");
        heading.textContent = option.group;
        list.append(heading);
      }
      list.append(rowFor(option, index, chosen));
    });
    if (!list.querySelector(".gk-opt")) {
      const none = doc.createElement("div");
      none.className = "gk-none";
      none.setAttribute("role", "presentation");
      none.textContent = "Không tìm thấy";
      list.append(none);
    }
  }

  function activeRow(state) {
    const rows = [...state.list.querySelectorAll(".gk-opt")];
    const match = rows.find(
      (row) => state.options[Number(row.dataset.i)].value === state.activeValue,
    );
    return match || rows[0] || null;
  }

  function paintActive(state, { reveal = true } = {}) {
    if (!state.open) return;
    const row = activeRow(state);
    for (const item of state.list.querySelectorAll(".gk-opt")) {
      item.toggleAttribute("data-active", item === row);
    }
    if (!row) {
      state.activeEl = null;
      state.button.removeAttribute("aria-activedescendant");
      state.search?.removeAttribute("aria-activedescendant");
      return;
    }
    state.activeEl = row;
    state.activeValue = state.options[Number(row.dataset.i)].value;
    state.button.setAttribute("aria-activedescendant", row.id);
    state.search?.setAttribute("aria-activedescendant", row.id);
    // The list scrolls itself. scrollIntoView would also move the page, and a
    // page scroll closes the list: on a long page a list could shut as it opened.
    if (reveal) {
      const box = state.list.getBoundingClientRect();
      const here = row.getBoundingClientRect();
      if (here.top < box.top) state.list.scrollTop -= box.top - here.top;
      else if (here.bottom > box.bottom) state.list.scrollTop += here.bottom - box.bottom;
    }
  }

  function open(state, how, startAt) {
    if (openMenu) close(openMenu, { focus: false });
    state.open = true;
    state.grown = 0;
    state.pointerY = how === "mouse" ? lastPointerY : null;
    state.openedByPress = how === "mouse";
    state.roomHook = state.config.needRoom;
    state.pageTop = doc.scrollingElement?.scrollTop ?? 0;
    openMenu = state;

    build(state);
    const label = state.config.label || "Chọn";
    state.list.setAttribute("aria-label", label);
    (doc.body || doc.documentElement).append(state.menu);
    state.button.setAttribute("aria-expanded", "true");
    state.button.setAttribute("aria-controls", "gk-list");

    let start = currentOption(state)?.value;
    if (startAt === "last") start = state.options[state.options.length - 1]?.value;
    if (startAt === "next") {
      const index = state.options.findIndex((option) => option.value === state.value);
      start = state.options[Math.min(index + 1, state.options.length - 1)]?.value;
    }
    state.activeValue = start;
    paintActive(state);
    place(state);

    if (state.config.search) state.search.focus({ preventScroll: true });
    else state.button.focus({ preventScroll: true });
    align(state);
    listen(true);
  }

  /* Where the list goes: below the trigger, above it when only above has room,
   * and inside the window always (it is a web view: nothing paints outside it).
   * When neither side has room the panel is asked to grow, and the placement is
   * measured again in the room it gave. */
  function place(state) {
    const { button, menu } = state;
    if (!button.isConnected) {
      close(state, { focus: false });
      return;
    }
    // Two passes at most: one to measure, one after the panel gave room.
    for (let pass = 0; pass < 2; pass++) {
      const rect = button.getBoundingClientRect();
      const width = viewWidth();
      const height = viewHeight();
      menu.style.maxHeight = "";
      const want = state.config.search ? 300 : 180;
      const box = Math.min(Math.max(rect.width, want), width - EDGE * 2);
      menu.style.width = box + "px";
      menu.style.maxHeight = height - EDGE * 2 + "px";
      const natural = menu.offsetHeight;
      const below = height - rect.bottom - EDGE - GAP;
      const above = rect.top - EDGE - GAP;

      let up;
      let room;
      if (natural <= below) {
        up = false;
        room = below;
      } else if (natural <= above) {
        up = true;
        room = above;
      } else {
        // Neither side has room: this is the panel, and it can grow downward, so
        // the room to ask for is what the list still misses there. A list longer
        // than the panel would ever show is scrolled, not asked for whole.
        up = false;
        room = below;
        if (state.roomHook && !state.grown) {
          const fits = Math.min(natural, state.config.search ? 420 : 360);
          const need = Math.ceil(fits - below) + 2;
          state.grown = need;
          state.roomHook(need);
          // The hook has chosen the new height by the time it returns; measure it
          // now, because a frame callback may not run before a screenshot.
          continue;
        }
      }

      const size = Math.min(natural, Math.max(room, 84));
      menu.style.maxHeight = size + "px";
      menu.style.overflow = "hidden";
      const boxHeight = menu.offsetHeight;
      const top = up
        ? Math.max(EDGE, rect.top - GAP - boxHeight)
        : Math.min(rect.bottom + GAP, height - EDGE - boxHeight);
      const left = clamp(rect.left, EDGE, Math.max(EDGE, width - EDGE - box));
      menu.style.top = Math.max(EDGE, top) + "px";
      menu.style.left = left + "px";
      menu.dataset.up = up ? "1" : "0";
      state.up = up;
      state.boxWidth = box;
      return;
    }
  }

  /* With the pointer at the trigger, the choice it will land on is under it:
   * the list is scrolled so the current row sits near the pointer. */
  function align(state) {
    const row = state.activeEl;
    const list = state.list;
    if (!row || list.scrollHeight <= list.clientHeight + 1) return;
    const listBox = list.getBoundingClientRect();
    const aim =
      state.pointerY == null
        ? listBox.top + 40
        : clamp(state.pointerY, listBox.top + 20, listBox.bottom - 24);
    const centre = row.offsetTop + row.offsetHeight / 2;
    list.scrollTop = clamp(centre - (aim - listBox.top), 0, list.scrollHeight - list.clientHeight);
  }

  function close(state, options = {}) {
    if (!state || !state.open) return;
    state.open = false;
    if (openMenu === state) openMenu = null;
    listen(false);
    state.menu.remove();
    state.menu = null;
    state.list = null;
    state.search = null;
    state.activeEl = null;
    state.buffer = "";
    state.button.setAttribute("aria-expanded", "false");
    state.button.removeAttribute("aria-controls");
    state.button.removeAttribute("aria-activedescendant");
    if (state.grown && state.roomHook) {
      state.roomHook(-state.grown);
      state.grown = 0;
    }
    if (options.focus) state.button.focus({ preventScroll: true });
  }

  function choose(state, option) {
    if (!option) return;
    const before = state.value;
    state.value = option.value;
    paintButton(state);
    close(state, { focus: true });
    if (before !== option.value && state.config.onChange) state.config.onChange(option.value, option);
  }

  function moveBy(state, delta) {
    const rows = [...state.list.querySelectorAll(".gk-opt")];
    if (!rows.length) return;
    const at = rows.indexOf(state.activeEl);
    const row = rows[clamp((at < 0 ? 0 : at) + delta, 0, rows.length - 1)];
    state.activeValue = state.options[Number(row.dataset.i)].value;
    paintActive(state);
  }

  function typeAhead(state, char) {
    const now = Date.now();
    if (!state.buffer || now - state.bufferAt > 700) state.buffer = "";
    state.buffer += char;
    state.bufferAt = now;
    const needle = fold(state.buffer);
    const rows = [...state.list.querySelectorAll(".gk-opt")];
    const start = rows.indexOf(state.activeEl);
    // The row already highlighted is kept while it still starts a word, so each
    // further letter narrows that word instead of starting the search again;
    // a match inside a word gives way to a label that starts with the letters.
    if (start >= 0 && rank(state.options[Number(rows[start].dataset.i)], needle) < 2) {
      state.activeValue = state.options[Number(rows[start].dataset.i)].value;
      paintActive(state);
      return;
    }
    // A new word starts its search at the top of the list; a letter added to a
    // word that matched nothing carries on from where the search had got to.
    const from = state.buffer.length === 1 ? 0 : start + 1;
    let best = null;
    let bestRank = 3;
    for (let step = 0; step < rows.length; step++) {
      const row = rows[(from + step) % rows.length];
      const rankHere = rank(state.options[Number(row.dataset.i)], needle);
      if (rankHere < bestRank) {
        best = row;
        bestRank = rankHere;
        if (rankHere === 0) break;
      }
    }
    if (!best) return;
    state.activeValue = state.options[Number(best.dataset.i)].value;
    paintActive(state);
  }

  /* How well a label answers the typed letters: the word starts with them,
   * a word inside the label starts with them, or they are in there somewhere;
   * 3 is no match at all. */
  function rank(option, needle) {
    const label = fold(option.label);
    if (label.startsWith(needle)) return 0;
    if (label.split(/\s+/).some((part) => part.startsWith(needle))) return 1;
    if (label.includes(needle)) return 2;
    return 3;
  }

  function onMenuKey(event) {
    const state = openMenu;
    if (!state) return;
    const key = event.key;
    if (key === "Escape") {
      event.preventDefault();
      event.stopPropagation();
      close(state, { focus: true });
      return;
    }
    if (key === "Tab") {
      close(state, { focus: false });
      return;
    }
    if (key === "Enter" || key === " ") {
      if (key === " " && state.search && doc.activeElement === state.search) return;
      event.preventDefault();
      const row = state.activeEl;
      if (row) choose(state, state.options[Number(row.dataset.i)]);
      return;
    }
    if (key === "ArrowDown") moveBy(state, 1);
    else if (key === "ArrowUp") moveBy(state, -1);
    else if (key === "Home") moveBy(state, -1e6);
    else if (key === "End") moveBy(state, 1e6);
    else if (key === "PageDown") moveBy(state, 5);
    else if (key === "PageUp") moveBy(state, -5);
    else if (key.length === 1 && !event.ctrlKey && !event.metaKey && !event.altKey) {
      if (state.search) return;
      event.preventDefault();
      typeAhead(state, key);
      return;
    } else return;
    event.preventDefault();
  }

  /* Everything below is one session of listeners, on while a list is open. */
  const onDocDown = (event) => {
    const state = openMenu;
    if (!state) return;
    if (state.button.contains(event.target) || state.menu.contains(event.target)) return;
    close(state, { focus: false });
  };

  // The pointer points at a row whether or not a button is down, and Enter
  // takes the row it points at.
  const onDocMove = (event) => {
    const state = openMenu;
    if (!state) return;
    const row = event.target.closest?.(".gk-opt");
    if (!row || !state.menu.contains(row)) return;
    if (event.clientY === state.hoverY && row === state.activeEl) return;
    state.hoverY = event.clientY;
    state.activeValue = state.options[Number(row.dataset.i)].value;
    paintActive(state);
  };

  const onDocUp = (event) => {
    const state = openMenu;
    if (!state || event.button !== 0) return;
    const row = event.target.closest?.(".gk-opt");
    if (row && state.menu.contains(row)) {
      choose(state, state.options[Number(row.dataset.i)]);
      return;
    }
    if (state.openedByPress) {
      // The click that opened the list is not the click that closes it.
      state.openedByPress = false;
      return;
    }
    if (!state.button.contains(event.target) && !state.menu.contains(event.target)) {
      close(state, { focus: false });
    }
  };

  const onScroll = (event) => {
    const state = openMenu;
    if (!state) return;
    const target = event.target;
    // A scroll left over from a list that is already gone is not this page's.
    if (state.menu.contains(target) || target?.isConnected === false) return;
    // Nor is a scroll the page finished before this list opened: its event can
    // still arrive a frame later, and it must not shut a list nobody scrolled.
    const page = doc.scrollingElement;
    if ((target === doc || target === page) && (page?.scrollTop ?? 0) === state.pageTop) return;
    close(state, { focus: false });
  };

  const onFocusIn = (event) => {
    const state = openMenu;
    if (!state) return;
    if (state.button.contains(event.target) || state.menu.contains(event.target)) return;
    close(state, { focus: false });
  };

  const onResize = () => {
    if (openMenu) place(openMenu);
  };

  const onBlur = () => {
    if (openMenu) close(openMenu, { focus: false });
  };

  function listen(on) {
    const method = on ? "addEventListener" : "removeEventListener";
    doc[method]("mousedown", onDocDown, true);
    doc[method]("mousemove", onDocMove, true);
    doc[method]("mouseup", onDocUp, true);
    doc[method]("keydown", onMenuKey, true);
    doc[method]("scroll", onScroll, true);
    doc[method]("focusin", onFocusIn, true);
    window[method]("resize", onResize);
    window[method]("blur", onBlur);
  }

  /* ---- the tip --------------------------------------------------------- */

  /* The tip is made when it shows and taken away when it hides: a box that
   * only ever changes from display:none is a box some web views forget to paint. */
  let tipEl = null;
  let tipOwner = null;
  let tipTimer = 0;
  let tipTop = 0;
  let tipTouch = false;
  let tipWatch = 0;
  let pressAt = 0;

  const tipped = (node) => (node && node.nodeType === 1 ? node.closest("[data-tip]") : null);

  /* A repaint can replace the element a tip hangs from while the tip is up;
   * the tip must not outlive it. */
  function watchTipOwner() {
    unwatchTipOwner();
    tipWatch = new MutationObserver(() => {
      if (tipOwner && !tipOwner.isConnected) hideTip();
    });
    tipWatch.observe(doc.body || doc.documentElement, { childList: true, subtree: true });
  }

  function unwatchTipOwner() {
    if (!tipWatch) return;
    tipWatch.disconnect();
    tipWatch = 0;
  }

  function makeTip() {
    tipEl = doc.createElement("div");
    tipEl.className = "gk-tip";
    tipEl.id = "gk-tip";
    tipEl.setAttribute("role", "tooltip");
    (doc.body || doc.documentElement).append(tipEl);
    return tipEl;
  }

  function placeTip(el) {
    const rect = el.getBoundingClientRect();
    const width = viewWidth();
    const height = viewHeight();
    // Layout size, not the painted box: the tip scales in, and where it is
    // placed must not depend on which frame the animation is on.
    const boxWidth = tipEl.offsetWidth;
    const boxHeight = tipEl.offsetHeight;
    const left = clamp(rect.left + (rect.width - boxWidth) / 2, TIP_EDGE, width - TIP_EDGE - boxWidth);
    let top = rect.bottom + TIP_EDGE;
    if (top + boxHeight > height - TIP_EDGE && rect.top - TIP_EDGE - boxHeight >= TIP_EDGE) {
      top = rect.top - TIP_EDGE - boxHeight;
    }
    tipEl.style.left = Math.round(left) + "px";
    tipEl.style.top = Math.round(clamp(top, TIP_EDGE, height - TIP_EDGE - boxHeight)) + "px";
  }

  function showTip(el) {
    if (!el || tipOwner === el) return;
    clearTimeout(tipTimer);
    tipTimer = 0;
    const text = el.getAttribute("data-tip");
    if (!text) return;
    if (tipOwner) release(tipOwner);
    tipOwner = el;
    if (!tipEl) makeTip();
    // While it shows, a rebuild that takes its control away takes it too.
    watchTipOwner();
    // The page's scroll position when the tip went up: a scroll event that
    // reports the same position is a left-over and must not take it down.
    tipTop = doc.scrollingElement?.scrollTop ?? 0;
    tipEl.replaceChildren(doc.createTextNode(text));
    const key = el.getAttribute("data-tip-key");
    if (key) {
      const cap = doc.createElement("kbd");
      cap.textContent = key;
      tipEl.append(cap);
    }
    placeTip(el);
    const ids = (el.getAttribute("aria-describedby") || "").split(/\s+/).filter(Boolean);
    if (!ids.includes("gk-tip")) el.setAttribute("aria-describedby", [...ids, "gk-tip"].join(" "));
  }

  function release(el) {
    const ids = (el.getAttribute("aria-describedby") || "").split(/\s+/).filter(Boolean);
    const rest = ids.filter((id) => id !== "gk-tip");
    if (rest.length) el.setAttribute("aria-describedby", rest.join(" "));
    else el.removeAttribute("aria-describedby");
  }

  function hideTip() {
    clearTimeout(tipTimer);
    tipTimer = 0;
    if (!tipOwner) return;
    release(tipOwner);
    tipOwner = null;
    unwatchTipOwner();
    if (tipEl) {
      tipEl.remove();
      tipEl = null;
    }
  }

  doc.addEventListener("pointerover", (event) => {
    if (event.pointerType === "touch") return;
    // The control that owned the tip was rebuilt away: the tip goes with it.
    if (tipOwner && !tipOwner.isConnected) hideTip();
    const el = tipped(event.target);
    if (!el) return;
    if (el === tipOwner) return;
    // From cold, the wait; from a tip that was up, at once — the leave has
    // already shown this control's tip (see pointerout).
    const instant = Boolean(tipOwner);
    clearTimeout(tipTimer);
    tipTimer = setTimeout(() => showTip(el), instant ? 0 : TIP_WAIT);
  });

  doc.addEventListener("pointerout", (event) => {
    if (event.pointerType === "touch") return;
    const el = tipped(event.target);
    if (!el) return;
    const next = tipped(event.relatedTarget);
    if (next === el) return;
    if (tipOwner === el) {
      // Straight from one tipped control to the next is one movement: the next
      // tip shows at once. Anywhere else, the tip goes at once.
      if (next) showTip(next);
      else hideTip();
    } else {
      clearTimeout(tipTimer);
      tipTimer = 0;
    }
  });

  doc.addEventListener("pointerdown", (event) => {
    const el = tipped(event.target);
    if (event.pointerType !== "touch") {
      pressAt = Date.now();
      hideTip();
      return;
    }
    if (!el) return;
    tipTouch = true;
    clearTimeout(tipTimer);
    tipTimer = setTimeout(() => {
      showTip(el);
      tipTouch = true;
    }, TIP_WAIT + 50);
  });

  const endTouch = () => {
    if (!tipTouch) return;
    tipTouch = false;
    hideTip();
  };
  doc.addEventListener("pointerup", endTouch);
  doc.addEventListener("pointercancel", endTouch);

  doc.addEventListener("focusin", (event) => {
    const el = tipped(event.target);
    if (!el) return;
    // Focus from the keyboard shows at once; focus that follows a click does not.
    if (Date.now() - pressAt < 120) return;
    showTip(el);
  });

  doc.addEventListener("focusout", (event) => {
    const el = tipped(event.target);
    if (el && tipOwner === el) hideTip();
  });

  doc.addEventListener("keydown", (event) => {
    if (event.key === "Escape" && tipOwner) hideTip();
  }, true);

  doc.addEventListener("scroll", (event) => {
    if (!tipOwner) return;
    const page = doc.scrollingElement;
    if ((event.target === doc || event.target === page) && (page?.scrollTop ?? 0) === tipTop) return;
    hideTip();
  }, true);

  // A resize moves the control, not the person's intention: the tip follows it
  // instead of disappearing, and a tip that is still waiting is left alone.
  window.addEventListener("resize", () => {
    if (tipOwner && tipEl) placeTip(tipOwner);
  });

  window.Menu = {
    attach,
    set,
    close: () => {
      if (openMenu) close(openMenu, { focus: true });
    },
  };
  window.Tip = { hide: hideTip, show: showTip };

  /* The radio a key moves to in a drawn radio group: arrows step and stop at
   * the ends, Home and End jump. Null when the key is not the group's. */
  window.radioTarget = (event, buttons) => {
    const step = { ArrowRight: 1, ArrowDown: 1, ArrowLeft: -1, ArrowUp: -1 }[event.key];
    const jump = { Home: 0, End: buttons.length - 1 }[event.key];
    if (!buttons.length || (step === undefined && jump === undefined)) return null;
    event.preventDefault();
    const at = buttons.indexOf(event.target);
    const from =
      at >= 0 ? at : buttons.findIndex((button) => button.getAttribute("aria-checked") === "true");
    return buttons[jump ?? Math.min(buttons.length - 1, Math.max(0, from + step))];
  };
})();
