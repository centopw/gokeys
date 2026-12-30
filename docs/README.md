# goKeys research and design record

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
| [`04-ui-options.md`](04-ui-options.md) | historical Fluent shell exploration |
| [`05-feature-parity.md`](05-feature-parity.md) | every behaviour and setting to keep, with the legacy default values |

## `harness/` — the acceptance oracle

| file | what it is |
|---|---|
| [`harness/golden.json`](harness/golden.json) | 503 golden vectors: key sequence + config in, output bytes out. The single source of truth for engine behaviour, replayed by `crates/gokeys-core/tests/golden.rs` |
| [`harness/run.sh`](harness/run.sh) | builds the legacy C++ engine headless and verifies or regenerates the vectors |
| [`harness/shim.cpp`](harness/shim.cpp) | the three app-layer globals the engine needs (`vAllowConsonantZFWJ`, `vAutoCapsMacro`, `vCheckSpelling`) |
| [`harness/driver.cpp`](harness/driver.cpp) | the driver: key-token grammar, the host mirror of `vKeyHandleEvent`, hex output |

`run.sh` compiles `Sources/OpenKey/engine/*.cpp`, which lives in the legacy tree
and is **not** part of this repository: the script is the recorded recipe for
producing the oracle, and `golden.json` is the oracle. Do not hand-edit
`golden.json`; regenerate it from the C++ source or leave it alone.

## Desktop design

Start with [Guided Setup A](gokeys/ui/guided-setup/README.md), the approved design
for new UI work. Its [interactive preview](gokeys/ui/guided-setup/preview.html)
uses the [design tokens](gokeys/ui/guided-setup/tokens.css). The
[settings app](../apps/settings/README.md) documents the current implementation.

The [old shell](gokeys/ui/design.html), [option B](gokeys/ui/option-b.html),
[page studies](gokeys/ui/pages/) and [screenshots](gokeys/ui/shots/) preserve
the earlier design exploration.
