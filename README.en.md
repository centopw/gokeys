<p align="center"><img src="docs/images/banner.png" alt="goKeys, a Vietnamese keyboard for the Mac"></p>
<p align="center">Type Vietnamese in any app on your Mac.</p>
<p align="center"><a href="README.md">Tiếng Việt</a> · <a href="https://github.com/centopw/gokeys/releases">Download</a> · <a href="https://github.com/centopw/gokeys/issues">Report a problem</a></p>

Your keyboard has no `ế` or `ư`. goKeys turns ordinary keys into Vietnamese letters while you type:

| You type | You get | Typing style |
|---|---|---|
| `tieengs Vieetj` | tiếng Việt | Telex |
| `tie61ng Vie65t` | tiếng Việt | VNI |

![The goKeys settings window](docs/images/window.png)

## What it does

- **Switch with one shortcut.** Press <kbd>⌥</kbd> <kbd>Z</kbd> to go between Vietnamese and English. The menu bar shows **V** or **E**.
- **Remembers each app.** Vietnamese in your chat app, English in your code editor, without switching by hand.
- **Gõ tắt (text shortcuts).** Type `vn`, get `Việt Nam`.
- **Try it first.** The settings window has a box to test your typing style before you give any permission.
- **Old documents.** Types and converts Unicode, TCVN3 (ABC), VNI Windows, Unicode tổ hợp and CP1258.
- **Tells you when something is wrong.** If macOS blocks goKeys or another app locks the keyboard, the menu says so and says what to do.
- **Private.** goKeys has no network code, and by default it saves nothing you type. If you turn on **Ghi nhớ từ đã sửa** (remember corrected words), it keeps only the words you changed back and the word right before each one, on your Mac. You can see or delete them at any time.

## Is it ready?

| System | Status |
|---|---|
| macOS 12 or newer, Apple silicon and Intel | **Beta.** Used every day by its author. |
| Windows, Linux | Not usable yet. The code is here, but there is no app to install. |

**Smart typing (experimental).** goKeys can decide word by word, so `tôi quên password rồi` works without switching languages. It is off until you turn on **Gõ thông minh** in the settings window. If it gets a word wrong, press <kbd>⌃</kbd> <kbd>⌥</kbd> <kbd>Z</kbd> to flip it. It works with Unicode only.

## Install on a Mac

With [Homebrew](https://brew.sh):

```sh
brew install --cask centopw/tap/gokeys
```

If Homebrew says the tap is not trusted, run `brew trust --cask centopw/tap/gokeys` and try again. If you already installed goKeys by hand, quit it first and add `--force`, so Homebrew takes over that copy; your settings stay. Then open goKeys and go on from step 3.

Or by hand:

1. Download **goKeys.dmg** from [Releases](https://github.com/centopw/gokeys/releases) and open it.
2. Drag **goKeys** onto **Applications**.
3. Open goKeys. macOS will refuse the first time, because this beta is not registered with Apple. Go to **System Settings → Privacy & Security**, scroll down and click **Open Anyway**.
4. Follow the short setup. goKeys needs one permission to read and type keys: turn on **goKeys** under **Accessibility**.
5. Quit other Vietnamese keyboards, so letters are not typed twice.

A **V** in the menu bar means you can type.

**To update**, run `brew upgrade --cask gokeys` and open goKeys again: typing is off until you do. Without Homebrew, quit goKeys, download the new **goKeys.dmg** and replace the app. [What changed (in Vietnamese)](CHANGELOG.md).

**Updating from 0.2.0 or older** you have to give the permission once more: remove goKeys from the **Accessibility** list with **–**, then add it back. If goKeys is also listed under **Input Monitoring**, remove it there and leave it out: goKeys no longer needs it, and the old entry blocks your typing. From 0.3.0 on, updates keep it. macOS may still ask you to click **Open Anyway** (step 3) for each new download, because goKeys is not registered with Apple.

**To remove it** with Homebrew, run `brew uninstall --cask gokeys`; add `--zap` to delete your settings too. Without Homebrew, turn off **Khởi động cùng máy** (start at login) in the settings window, quit goKeys from the menu bar and drag it to the Trash. Your settings stay in `~/Library/Application Support/gokeys`; delete that folder too if you want them gone.

## If it does not type

| What you see | What to do |
|---|---|
| **E** in the menu bar | Press <kbd>⌥</kbd> <kbd>Z</kbd>. |
| The menu asks for permission | Follow step 4 above. If the switch is already on, remove goKeys from the list and add it again. Also remove it from **Input Monitoring** if it is listed there. |
| It stops in one place, such as a password box | Normal. macOS hides those keys from every app. It comes back when you leave the box. |
| Letters appear twice | Another Vietnamese keyboard is running. Quit it. |

Still stuck? [Open an issue](https://github.com/centopw/gokeys/issues) and paste the output of this command. It lists settings and counters, never your text:

```sh
/Applications/goKeys.app/Contents/MacOS/gokeysd status
```

## Build it yourself

You need [Rust](https://rustup.rs) and Apple's command line tools (`xcode-select --install`).

```sh
git clone https://github.com/centopw/gokeys.git
cd gokeys
scripts/dev-signing.sh      # once: a local signature, so the permission survives rebuilds
scripts/install-macos.sh    # build, check and install /Applications/goKeys.app
```

Before you send a change:

```sh
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

| Folder | What is in it |
|---|---|
| `crates/gokeys-core` | The typing rules: a key goes in, a text change comes out |
| `crates/gokeys-macos`, `-windows`, `-linux` | Reading and sending keys on each system |
| `crates/gokeys-daemon` | The background program that connects the two |
| `crates/gokeys-smart` | Smart typing: Vietnamese or English, word by word |
| `apps/settings` | The window and the menu-bar panel |
| `packaging/homebrew` | The Homebrew cask |
| `docs` | Why things work the way they do |

To publish a version, change `version` in `Cargo.toml`, add a section with that number, in Vietnamese, to [CHANGELOG.md](CHANGELOG.md), then push a tag (`v0.3.0`). GitHub runs every check, builds the app for both kinds of Mac, signs it, publishes it with that section as its notes, and updates the [Homebrew tap](https://github.com/centopw/homebrew-tap). The tap needs the `TAP_TOKEN` secret: a token that can write to `centopw/homebrew-tap`. Signing needs the certificate made once with `scripts/dev-signing.sh --release`. Keep its backup: a new certificate means everyone has to give the permission again.

## License

goKeys is free software under the [GNU GPL 3.0](LICENSE). Its typing engine is ported from [OpenKey](https://github.com/tuyenvm/OpenKey), © 2019 Tuyen Mai, also GPL 3.0.
