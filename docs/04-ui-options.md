# 04 — Historical Fluent shell study

For current UI work, use [Guided Setup A](gokeys/ui/guided-setup/README.md).
The option letters below refer to an earlier comparison.

The earlier Fluent direction used a shell with an inset panel and a separate
header. See the [study](gokeys/ui/option-b.html), [render](gokeys/ui/shots/option-b-window.png),
[shell](gokeys/ui/design.html) and [page mockups](gokeys/ui/pages/).

## Structure — shell first, content inside

```
shell #15171A
├─ top bar: traffic lights · tab strip · live chips · search
├─ workspace (10px gutter)
│   ├─ sidebar 216px — part of the shell, no panel, no border
│   ├─ [ panel ] content — radius 12, own header "Bộ gõ › cấu hình" + actions
│   │            └─ footer: docked composer, hairline separated
│   └─ [ panel ] rail 284px — own header "Trạng thái › trực tiếp"
└─ status bar
```

The sidebar is not a card: it sits on the shell background like a rail of the app itself. Both right-hand regions are panels floating inside the shell, each with a 38 px header carrying a breadcrumb and window actions — that is what makes the content feel contained instead of printed on the window.

## Tokens

| Token | Value | Use |
|---|---|---|
| shell / bar / panel | `#15171A` / `#1A1C1E` / `#1E2124` | shell, bars, panels |
| panel-head / card | `#212427` / `#232629` + `#303538` hairline | panel headers, setting groups |
| ink / ink-2 / ink-3 / muted | `#E9EDEB` / `#A7B0AC` / `#95A09B` / `#949F9A` | all ≥4.5:1 |
| accent | `#12A87B`, tint `#123B2C`, ink `#7CE9B4` | active tab, toggles, caret, send |
| warn | `#32251A` / `#4A3722` / `#E7B27C` | permission states only |
| radii | 12 panel+composer · 8 card · 6 control · 16 pill | four steps |
| type | 11 / 12 / 13 / 20 | four sizes |
| rows | 36 px min, 13 px gutter, 11 px description | density |

## Details that were fixed deliberately

- Titles are not duplicated: panel header carries the location (`Bộ gõ › cấu hình`), the page title carries the subject (`Cấu hình bộ gõ`).
- All popups share the same 146 px box and text left edge, so the control column reads as one line down the panel.
- Segmented controls inside rows are 26 px tall to match popups and toggles; nothing in a row is a different height.
- Toggle knobs are light on both states; the accent track carries the on/off meaning.
- Inactive tabs have no dot — only the active tab is marked.
- Version appears once (sidebar foot); the status bar carries the build.
- The composer is separated from the scrolling body by a hairline, so a row cut at the scroll boundary reads as "more below", not as an overlap.
- Icons use one stroke weight (1.5) throughout.

## Shell parts

- **Top bar** (46 px): traffic lights, sidebar toggle, tabs `Tổng quan · Bộ gõ · Gõ tắt +`, then engine chip, permission chip, search.
- **Sidebar**: product mark + collapse, sectioned leaves at 26 px, active leaf filled with accent icon, counts right-aligned, version pinned.
- **Content panel**: header (breadcrumb + expand/close), body with page title, permission card, grouped rows, footer composer.
- **Rail panel**: `Đang gõ` (keys → word, rule, delete/type counts), `Sức khoẻ` (tap, permission, memory, normalisation), `Ứng dụng đang mở`, `Gõ tắt gần đây`.
- **Status bar** (28 px): mode · encoding · latency · permission, build at right.

## Permission surface

A warn card above the first group, mirrored in the top-bar chip and the status bar so it cannot be missed, and clearing itself when the grant lands.

| State | Where | Action |
|---|---|---|
| missing | card + top chip + status bar | Mở Cài đặt / Bắt đầu lại |
| waiting | card shows progress, rechecks itself | none |
| granted | card gone, chip green | — |
| partial / scoped | card names covered apps | chọn ứng dụng |
| stale entry | card reads "đã bật nhưng không có hiệu lực" | reset + re-ask |
| engine stopped | chip and rail amber, card shows last tap event | khởi động lại bộ gõ |

## Cross-platform

Windows: same shell, WinUI `NavigationView` + Mica underneath, 4 px control corners. Linux: same shell with the desktop's own title bar and GTK control metrics. Only chrome and control metrics change; accent discipline, panel layering, row density and the composer stay identical.

## Lint

`npx lowchrome --url … --viewport 1440x900` → only `card-ception` remains (shell → panel → card → popup). Kept deliberately: a panel and a card are different things to a user, and a popup must look like a control. Token, contrast and alignment checks pass — 4 type sizes, 4 radii, no sub-4.5:1 text, no sibling drift.
