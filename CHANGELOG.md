# Changes

Each section becomes the text of that version's GitHub release.

## 0.3.0

**Updating from 0.2.0 or older?** Give the permission once more: in **System Settings → Privacy & Security → Accessibility**, remove goKeys with **–** and add it back. If goKeys is also listed under **Input Monitoring**, remove it there and leave it out. From this version on, updates keep the permission.

### New
- **Redesigned settings.** Six pages in a sidebar: Bộ gõ, Gõ tắt, Ứng dụng, Phím tắt, Chuyển mã and Hệ thống. The menu bar panel has the same look.
- **Install with Homebrew:** `brew install --cask centopw/tap/gokeys`.
- **Clearer first setup.** It shows each step of giving the permission, and a small banner stays with System Settings so you can drag goKeys into the list.
- **A page to support the project**, with a VietQR code.

### Changed
- **One permission instead of two.** goKeys only needs Accessibility.
- **An old Input Monitoring entry no longer stops typing without a word.** goKeys names it, shows how to remove it, and restarts by itself afterwards.
- **Every release is signed with the same certificate**, so macOS recognises updates.
- **Smart typing (experimental)** reads VNI by its own rules, so plain English typed with VNI stays as typed. It also leaves a word alone when it cannot tell exactly what is on screen, for example after a text shortcut.
- goKeys is now under the GNU GPL 3.0, with credit to OpenKey.

### Fixed
- The switch sound setting in the window is saved.
- Settings stays on the page you opened instead of going back to the first one.
- The try-out box always shows Vietnamese, even in English mode, and long text stays in view.
- The switch shortcut no longer shows an extra **B**.
- Dragging goKeys from the permission banner no longer brings the main window to the front.
- The menu bar panel opens at its full height, without window buttons.

### Known problems
- macOS asks you to click **Open Anyway** for a new download, because goKeys is not registered with Apple.
- If you hide goKeys with ⌘H during setup, the banner stops following System Settings until you open the guide again.

## 0.2.0

### New
- **A short first setup:** typing style, habits, permission, ready.
- **A permission banner** over System Settings: drag goKeys into the list, and it brings you back when the permission arrives.
- **Smart typing (experimental, off by default).** Decides word by word between Vietnamese and English. <kbd>⌃</kbd> <kbd>⌥</kbd> <kbd>Z</kbd> flips the last word. Unicode only.
- Works with Latin keyboard layouts of other languages, and with Romaji input.

### Fixed
- Brackets around a word are kept: `[tooi` gives `[tôi`. Text shortcuts work after a bracket.
- Stretched words keep their marks (`dungsss`).
- Going back into a word with Backspace no longer deletes or doubles letters.

## 0.1.0

The first beta, for macOS 12 or newer on Apple silicon and Intel.

- Vietnamese typing with Telex and VNI in any app, and one shortcut to switch between Vietnamese and English.
- Remembers the language for each app.
- Text shortcuts (Gõ tắt).
- Types and converts Unicode, TCVN3 (ABC), VNI Windows, Unicode tổ hợp and CP1258.
- The menu says what is wrong when macOS or another app blocks typing.
- No network code, and what you type is never saved.
