# VieKeys research and design record

Everything a contributor needs to know about *why* the code looks the way it
does. These files are the pre-implementation research on the OpenKey 2.0.5
Objective-C app the project replaces; they were written against the legacy tree,
so paths like `Sources/OpenKey/engine/Engine.cpp` or `mac:OpenKey.mm` refer to
that tree, not to this repository.

| file | what it answers |
|---|---|
| [`01-liveness.md`](01-liveness.md) | why the old app runs but stops converting, and the seven rules the new transport must satisfy |
| [`02-input-pipeline.md`](02-input-pipeline.md) | the legacy engine keystroke by keystroke: host contract, config surface, word model, spelling gate, transformation path, encoder, and the bugs to preserve |
| [`03-platform-migration.md`](03-platform-migration.md) | what breaks on current OSes, the per-OS capture design, and the architecture this workspace implements |
| [`04-ui-options.md`](04-ui-options.md) | the chosen UI direction (option B) and the files that implement it |
| [`05-feature-parity.md`](05-feature-parity.md) | every behaviour and setting to keep, with the legacy default values |

## `harness/` — the acceptance oracle

| file | what it is |
|---|---|
| [`harness/golden.json`](harness/golden.json) | 503 golden vectors: key sequence + config in, output bytes out. The single source of truth for engine behaviour, replayed by `crates/viekeys-core/tests/golden.rs` |
| [`harness/run.sh`](harness/run.sh) | builds the legacy C++ engine headless and verifies or regenerates the vectors |
| [`harness/shim.cpp`](harness/shim.cpp) | the three app-layer globals the engine needs (`vAllowConsonantZFWJ`, `vAutoCapsMacro`, `vCheckSpelling`) |
| [`harness/driver.cpp`](harness/driver.cpp) | the driver: key-token grammar, the host mirror of `vKeyHandleEvent`, hex output |

`run.sh` compiles `Sources/OpenKey/engine/*.cpp`, which lives in the legacy tree
and is **not** part of this repository: the script is the recorded recipe for
producing the oracle, and `golden.json` is the oracle. Do not hand-edit
`golden.json`; regenerate it from the C++ source or leave it alone.

## `viekey/ui/` — the settings window design

The UI artefacts keep their source paths (`docs/viekey/ui/…` in the legacy tree
this project came from), which is why they sit one level down from the research
files rather than beside them.

| file | what it is |
|---|---|
| [`viekey/ui/design.html`](viekey/ui/design.html) | **the shipped shell**: window chrome plus the Tổng quan leaf and the Gõ group. Byte-identical to `apps/settings/ui/index.html`; `apps/settings` has a test that fails if the two ever diverge |
| [`viekey/ui/option-b.html`](viekey/ui/option-b.html) | the first direction-B render; `04-ui-options.md` names it, and it is kept for the reasoning behind the tokens |
| [`viekey/ui/pages/`](viekey/ui/pages/) | the finished page mocks: `tong-quan`, `ung-dung`, `go-tat`, `phim-tat`, `chuyen-ma`, `quyen-truy-cap`, with `NOTES.md` on how they were built |
| [`viekey/ui/shots/`](viekey/ui/shots/) | shell renders at 1440×900 and 1280×800, plus `shots/pages/` with both sizes of every page mock |

`design.html` and the shell shots are the shipped artefacts and a test keeps them
honest. The page mocks and their shots are a **snapshot**: they are produced on
the design side, and nothing in this repository can detect that the source has
moved on. Refresh them with `diff -r` against the design tree before copying — a
directory mtime is not evidence, a copy taken mid-edit looks identical to one
taken after it.

Design language is locked to Fluent: layered light-on-dark surfaces, 1px hairline
borders, 10–14 px radii, one muted accent, weight-contrast type, tabular numerals
for every number.
