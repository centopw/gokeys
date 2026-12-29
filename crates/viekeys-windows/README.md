# viekeys-windows

Windows transport for VieKeys. Status: skeleton — `WindowsTransport` compiles and
reports `Dead(NotRunning)`; nothing touches the OS yet.

## What this crate will implement

`docs/03-platform-migration.md` §5.2:

| concern | decision |
|---|---|
| capture | `WH_KEYBOARD_LL` on a dedicated thread with a message loop; Raw Input as the fallback, TSF as the later integrated option |
| injection | `SendInput` with `KEYEVENTF_UNICODE` for the replacement text, one unit at a time where the target needs it |
| latency | the hook never blocks: Windows unhooks a hook that misses its budget, which is the Windows shape of the macOS "tap disabled" failure |
| app identity | executable name of the foreground window's process, normalised to `AppId` |
| permissions | none per-app; elevated windows (`UAC`, Task Manager, MMC) are out of reach from a normal-integrity hook and stay documented as a limitation |
| settings | legacy values live in `HKEY_CURRENT_USER\SOFTWARE\TuyenMai\OpenKey`; the import path is `viekeys_core::legacy` |

`vRestoreIfWrongSpelling` and `SendKeyStepByStep` default *on* here and *off* on
macOS; `Config::legacy_defaults(Platform::Windows)` encodes that.

## Checking it later

```sh
cargo build -p viekeys-windows
```
