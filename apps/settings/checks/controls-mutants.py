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
            "    const left = clamp(rect.left + (rect.width - boxWidth) / 2, EDGE, width - EDGE - boxWidth);",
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
