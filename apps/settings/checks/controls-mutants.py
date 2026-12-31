"""The one-broken-thing copies that prove each check can go red.

`python3 controls-mutants.py NAME WORKDIR` edits a copy of controls.js,
controls.css or the demo page in WORKDIR. A mutation whose old text is not
there exits 3, so a check that silently stopped applying is a failure rather
than a pass.
"""
import pathlib
import sys

MUTANTS = {
    "static": [("controls-demo.html", '<main id="b">', '<main id="b"><select></select>')],
    "aria": [("controls.js", '      button.setAttribute("aria-haspopup", "listbox");\n', "")],
    "open-down": [
        (
            "controls.js",
            'button.addEventListener("mousedown", (event) => onButtonDown(event, state));',
            'button.addEventListener("click", (event) => onButtonDown(event, state));',
        )
    ],
    "press-drag": [
        (
            "controls.js",
            "      choose(state, state.options[Number(row.dataset.i)]);\n",
            "      state.activeValue = state.options[Number(row.dataset.i)].value;\n",
        )
    ],
    "click-away": [
        (
            "controls.js",
            "    if (state.button.contains(event.target) || state.menu.contains(event.target)) return;\n    close(state, { focus: false });\n",
            "    if (state.button.contains(event.target) || state.menu.contains(event.target)) return;\n",
        )
    ],
    "second-click": [
        (
            "controls.js",
            "    if (state.open) {\n      close(state, { focus: true });\n      return;\n    }\n",
            "    if (state.open) {\n      return;\n    }\n",
        )
    ],
    "hover": [
        (
            "controls.js",
            '    const row = event.target.closest?.(".gk-opt");\n    if (!row || !state.menu.contains(row)) return;\n    if (event.clientY === state.hoverY && row === state.activeEl) return;',
            '    const row = event.target.closest?.(".gk-opt");\n    if (!row || !state.menu.contains(row) || !(event.buttons & 1)) return;\n    if (event.clientY === state.hoverY && row === state.activeEl) return;',
        )
    ],
    "button": [("controls.js", "    if (!state || event.button !== 0) return;", "    if (!state) return;")],
    "typeahead-rank": [
        (
            "controls.js",
            "    if (label.startsWith(needle)) return 0;",
            "    if (label.includes(needle)) return 0;",
        )
    ],
    "repaint-scroll": [
        (
            "controls.js",
            "    paintActive(state, { reveal: false });\n    if (wasSearch)",
            "    paintActive(state);\n    if (wasSearch)",
        )
    ],
    "command": [
        (
            "controls.js",
            '    const stated = "value" in config;',
            '    const stated = config.value !== undefined;',
        )
    ],
    "needroom-amount": [
        (
            "controls.js",
            "        const need = Math.ceil(fits - below) + 2;",
            "        const need = Math.ceil(fits - Math.max(below, above)) + 2;",
        )
    ],
    "tip-repaint": [
        (
            "controls.js",
            "    tipWatch.observe(doc.body || doc.documentElement, { childList: true, subtree: true });",
            "    void 0;",
        )
    ],
    "tip-sweep": [
        (
            "controls.js",
            "    const instant = Boolean(tipOwner);\n    clearTimeout(tipTimer);",
            "    const instant = true;\n    clearTimeout(tipTimer);",
        )
    ],
    "tip-next": [
        (
            "controls.js",
            "      if (next) showTip(next);\n      else hideTip();",
            "      hideTip();",
        )
    ],
    "tip-next-wait": [
        (
            "controls.js",
            "      if (next) showTip(next);\n      else hideTip();",
            "      hideTip();\n      if (next) setTimeout(() => showTip(next), TIP_WAIT);",
        )
    ],
    "value-normal": [
        (
            "controls.js",
            "    const statedValue = stated ? (config.value ?? null) : state.value;",
            "    const statedValue = stated ? config.value : state.value;",
        )
    ],
    "keys": [("controls.js", '    if (key === "ArrowDown") moveBy(state, 1);', '    if (key === "ArrowDown") void 0;')],
    "typeahead": [
        (
            "controls.js",
            '  const fold = (text) =>\n    String(text ?? "")\n      .toLowerCase()\n      .replace(/đ/g, "d")\n      .normalize("NFD")\n      .replace(/[\\u0300-\\u036f]/g, "");',
            '  const fold = (text) => String(text ?? "").toLowerCase();',
        )
    ],
    "change": [
        (
            "controls.js",
            "    if (before !== option.value && state.config.onChange) state.config.onChange(option.value, option);",
            "    if (state.config.onChange) state.config.onChange(option.value, option);",
        )
    ],
    "repaint": [
        (
            "controls.js",
            "    if (!state.open) return;\n    // A repaint keeps the list open, its scroll and the focus where they are;",
            "    if (!state.open) return;\n    close(state, { focus: false });\n    // A repaint keeps the list open, its scroll and the focus where they are;",
        )
    ],
    "clamp": [
        (
            "controls.js",
            "    const left = clamp(rect.left, EDGE, Math.max(EDGE, width - EDGE - box));",
            "    const left = rect.left;",
        )
    ],
    "align": [
        (
            "controls.js",
            "    list.scrollTop = clamp(centre - (aim - listBox.top), 0, list.scrollHeight - list.clientHeight);",
            "    void centre;",
        )
    ],
    "hover-css": [("controls.css", ".gk-opt:hover,\n.gk-opt[data-active] {", ".gk-opt[data-active] {")],
    "needroom-layout": [
        (
            "controls.js",
            "          state.roomHook(need);\n          // The hook has chosen the new height by the time it returns; measure it\n          // now, because a frame callback may not run before a screenshot.\n          continue;",
            "          state.roomHook(need);",
        )
    ],
    "needroom": [("controls.js", "        state.roomHook(need);", "        void need;")],
    "search": [("controls.js", "        if (!hay.includes(needle)) return;", "        if (false) return;")],
    "scroll": [
        (
            "controls.js",
            '    doc[method]("scroll", onScroll, true);',
            '    doc[method]("scroll", () => {}, true);',
        )
    ],
    "tip-delay": [("controls.js", "  const TIP_WAIT = 450;", "  const TIP_WAIT = 2400;")],
    "tip-hide": [("controls.js", "      tipEl.remove();", "      void 0;")],
    "tip-desc": [
        (
            "controls.js",
            '    if (!ids.includes("gk-tip")) el.setAttribute("aria-describedby", [...ids, "gk-tip"].join(" "));',
            "    void ids;",
        )
    ],
    "tip-clamp": [
        (
            "controls.js",
            "    const left = clamp(rect.left + (rect.width - boxWidth) / 2, TIP_EDGE, width - TIP_EDGE - boxWidth);",
            "    const left = rect.left + (rect.width - boxWidth) / 2;",
        )
    ],
    "motion": [
        (
            "controls.css",
            "  animation: gk-menu-in var(--fast) var(--ease);",
            "  animation: gk-menu-in 400ms var(--ease);",
        )
    ],
    # ---- the guide's illustrations and the approved sizes ------------------
    "art-mark": [
        (
            "setup-art.js",
            '      host.dataset.art = name;\n',
            "",
        )
    ],
    # The whole typing page stops: one part still moving would be motion too.
    "art-motion": [
        ("setup.css", "  animation: keystroke var(--gk-feedback) var(--gk-ease) var(--press, 0ms);", "  animation: none;"),
        (
            "setup.css",
            "  animation: composeGlyph var(--gk-feedback) var(--gk-travel) calc(6 * var(--gk-stagger));",
            "  animation: none;",
        ),
    ],
    "art-shared": [("setup.css", "  animation: wakeScreen var(--gk-enter) var(--gk-travel);", "  animation: keyArrives var(--gk-move) var(--gk-ease);")],
    "art-props": [
        (
            "setup.css",
            "@keyframes keystroke {\n  0%,\n  100% {\n    transform: var(--seat);",
            "@keyframes keystroke {\n  0%,\n  100% {\n    left: 0;\n    transform: var(--seat);",
        )
    ],
    "art-wake": [
        (
            "setup-art.js",
            "      host.innerHTML = page.build(args);",
            "      if (host.childElementCount) return;\n      host.innerHTML = page.build(args);",
        )
    ],
    "art-focus": [("setup.css", "  outline: var(--gk-focus-width) solid var(--gk-focus);", "  outline: 1px solid var(--gk-focus);")],
    "art-focus-input": [
        (
            "setup.css",
            '.setup :is(button, a, summary, input[type="checkbox"], [role="button"], [role="radio"], [role="switch"], [tabindex]):focus-visible {',
            '.setup :is(button, a, summary, input, input[type="checkbox"], [role="button"], [role="radio"], [role="switch"], [tabindex]):focus-visible {',
        )
    ],
    "art-focus-face": [
        (
            "setup.css",
            '.setup :is(button, [role="button"]):has(> .keyFace):focus-visible {',
            '.setup :is(button, [role="button"]):has(> .keyFace)X:focus-visible {',
        )
    ],
    "hover-caps": [
        (
            "setup.css",
            '.setup:has([data-kind="bubble"]:focus-within) .cap[data-cap="bubble"],\n.setup:has([data-kind="bubble"]:hover):not(:has([data-kind]:focus-within)) .cap[data-cap="bubble"] {',
            '.setup:has([data-kind="bubble"]:is(:hover, :focus-within)) .cap[data-cap="bubble"] {',
        )
    ],
    "art-focus-pick": [
        (
            "setup.css",
            ".setup button.pick:focus-visible {\n  outline: none;\n  box-shadow: none;\n}",
            ".setup button.pick:focus-visible {\n  outline-offset: 2px;\n}",
        )
    ],
    "art-typing-redraw": [
        ("setup-art.js", "        if (!changed) return;\n", "")
    ],
    "art-keyhole-stale": [
        (
            "setup-art.js",
            '            const keyhole = el.querySelector(".keyholeGlyph");\n            if (keyhole) keyhole.innerHTML = keyholeGlyph(state.monitor);\n',
            "",
        )
    ],
    "art-switch-halo": [
        (
            "setup.css",
            '.setup :is(button, a, summary, input[type="checkbox"], [role="button"], [role="radio"], [role="switch"], [tabindex]):focus-visible {',
            '.setup :is(button, a, summary, [role="button"], [role="radio"]):focus-visible {',
        )
    ],
    "art-row-radius": [("setup.css", "  border-radius: var(--r-c);\n}", "}")],
    "art-update-inplace": [
        (
            "setup-art.js",
            "        if (page.update) page.update(host, args);\n        else render();",
            "        render();",
        )
    ],
    "art-update-word": [
        (
            "setup-art.js",
            '    if (word) word.textContent = cfg.use_smart_switch_key ? "Hello" : cfg.modern_orthography ? "Hoà" : "Hòa";',
            '    if (word) word.textContent = "Hòa";',
        )
    ],
    "art-update-play": [
        (
            "setup-art.js",
            "      play: render,",
            "      play: () => { args = { ...initial }; render(); },",
        )
    ],
    "art-typing-method": [
        (
            "setup-art.js",
            "        { build: (state) => keyArt(0, state.method), place: seat },",
            '        { build: (state) => keyArt(0, "telex"), place: seat },',
        )
    ],
    "art-lag": [
        (
            "setup.css",
            ".setup-art .shine path:nth-child(2),\n.setup-art .typingDots circle:nth-child(2),\n.setup-art .hearts path:nth-child(2) {\n  --lag: var(--gk-stagger);",
            ".setup-art .shine path:nth-child(2),\n.setup-art .typingDots circle:nth-child(2),\n.setup-art .hearts path:nth-child(2) {\n  --lag: 0ms;",
        )
    ],
    "art-reduced": [
        (
            "setup.css",
            "  .setup,\n  .setup *,\n  .setup *::before,\n  .setup *::after {\n    animation: none !important;\n    transition: none !important;\n  }",
            "  .setup,\n  .setup *,\n  .setup *::before,\n  .setup *::after {\n    transition: none !important;\n  }",
        ),
        (
            "reset.css",
            "@media(prefers-reduced-motion:reduce){*{transition:none!important;animation:none!important}}",
            "",
        ),
    ],
    "support-list": [("support.js", 'row("bubble", "bubble",', 'row("nope", "bubble",')],
    "support-empty": [("support.js", "    if (hasCoffee()) {", "    if (true) {")],
    "support-open": [("support.js", '  const ISSUES = REPO + "/issues/new";', '  const ISSUES = REPO + "/issues";')],
    "support-qr": [
        (
            "support.js",
            'row("cup", "cup", "Mời một ly cà phê", "Ủng hộ qua VietQR bằng ứng dụng ngân hàng.", openQr)',
            'row("cup", "cup", "Mời một ly cà phê", "Ủng hộ qua VietQR bằng ứng dụng ngân hàng.", null)',
        )
    ],
    "support-qr-src": [("support.js", 'const QR_SRC = "vietqr.svg";', 'const QR_SRC = "vietqr.png";')],
    "support-qr-size": [("setup.css", "  width: 245px;", "  width: 120px;")],
    "support-qr-white": [
        (
            "setup.css",
            "  background: #fff;\n  box-shadow: 0 0 0 1px var(--rule);",
            "  background: transparent;\n  box-shadow: 0 0 0 1px var(--rule);",
        )
    ],
    "support-qr-motion": [
        (
            "setup.css",
            "  padding: 12px;\n  line-height: 0;",
            "  padding: 12px;\n  line-height: 0;\n  animation: gk-menu-in 140ms infinite;",
        )
    ],
    "support-back": [("support.js", '    render("cup");', '    render("");')],
    "support-copy": [
        (
            "support.js",
            'invoke("clipboard_write", { text: DETAILS.account })',
            'invoke("clipboard_write", { text: DETAILS.bank })',
        )
    ],
    "support-reaction": [
        (
            "setup.css",
            '.setup:has([data-kind="cup"]:focus-within) .hearts,\n.setup:has([data-kind="cup"]:hover):not(:has([data-kind]:focus-within)) .hearts {\n  opacity: 1;\n}',
            '.setup:has([data-kind="cup"]:focus-within) .hearts,\n.setup:has([data-kind="cup"]:hover):not(:has([data-kind]:focus-within)) .hearts {\n  opacity: 0;\n}',
        )
    ],
    "menu-size": [("controls.css", "  padding: var(--gk-menu-inset);", "  padding: 6px;")],
    "menu-option": [("controls.css", "  min-height: var(--gk-target);", "  min-height: 32px;")],
    "menu-gap": [("controls.css", "  margin-top: var(--gk-option-gap);", "  margin-top: 0;")],
    "menu-clear": [("controls.js", "  const EDGE = 12;", "  const EDGE = 8;")],
    "tip-stale": [
        (
            "controls.js",
            "    if ((event.target === doc || event.target === page) && (page?.scrollTop ?? 0) === tipTop) return;\n",
            "",
        )
    ],
    "menu-stale": [
        (
            "controls.js",
            "    if ((target === doc || target === page) && (page?.scrollTop ?? 0) === state.pageTop) return;\n",
            "",
        )
    ],
    "reduced": [
        (
            "controls.css",
            "    animation: none !important;",
            "    animation: gk-menu-in 140ms var(--ease) !important;",
        ),
        (
            "reset.css",
            "@media(prefers-reduced-motion:reduce){*{transition:none!important;animation:none!important}}",
            "",
        ),
    ],
}


def main():
    if len(sys.argv) != 3:
        print("usage: controls-mutants.py NAME WORKDIR", file=sys.stderr)
        return 2
    name, work = sys.argv[1], pathlib.Path(sys.argv[2])
    edits = MUTANTS.get(name)
    if not edits:
        print(f"controls-mutants: unknown mutant {name}", file=sys.stderr)
        return 2
    for file, old, new in edits:
        path = work / file
        text = path.read_text()
        if old not in text:
            print(f"controls-mutants: {name}: the text to break is not in {file}", file=sys.stderr)
            return 3
        path.write_text(text.replace(old, new, 1))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
