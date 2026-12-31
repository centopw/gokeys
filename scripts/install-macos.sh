#!/usr/bin/env bash
# Build and install goKeys.app on this Mac: the window (CFBundleExecutable)
# and the daemon inside one bundle, signed, verified, then swapped in atomically.
#
# Why a bundle and not `cargo run`: macOS binds an Accessibility grant to the
# code signature of the app that asked for it. A binary rebuilt in target/ has a
# new signature every time, so the grant goes stale and the app looks "granted
# but dead" — the exact failure this project exists to avoid. A bundle in a
# stable path, signed once with a stable identity, keeps the grant.
#
# Usage:
#   scripts/install-macos.sh                 # release build, sign, install
#   scripts/install-macos.sh --ad-hoc        # ad-hoc signing (grant dies on rebuild)
#   scripts/install-macos.sh --bundle DIR    # universal app in DIR, nothing installed (CI)
#   scripts/install-macos.sh --uninstall     # remove the app and its launchd job
#   scripts/install-macos.sh --help
#
# Environment:
#   GOKEYS_SIGN_ID      signing identity (default "VieKeys Dev")
#   GOKEYS_ALLOWADHOC=1 same as --ad-hoc
#   GOKEYS_APP_PATH     where to install (default /Applications/goKeys.app)
#   GOKEYS_OLD_APP      the app this one replaces (default /Applications/VieKeys.app)
#   GOKEYS_OPEN         the command that opens the installed app (default open)
#   PROFILE              cargo profile, release (default) or debug
set -euo pipefail

REPO="$(cd "$(dirname "$0")/.." && pwd)"
APP_NAME="goKeys"
BUNDLE_ID="com.centopw.gokeys"
TARGET_APP="${GOKEYS_APP_PATH:-/Applications/${APP_NAME}.app}"
# The launchd label, also the plist's file name in either place it can live.
LABEL="com.centopw.gokeys.daemon"
TARGET_NAME="$(basename "$TARGET_APP")"
TARGET_DIR="$(dirname "$TARGET_APP")"
IDENTITY="${GOKEYS_SIGN_ID:-VieKeys Dev}"
PROFILE="${PROFILE:-release}"
MIN_MACOS="12.0"
# The app these names replaced: its bundle, its launchd label and its folder.
# Retired once the new app is in place and verified — never before.
PREDECESSOR_APP="${GOKEYS_OLD_APP:-/Applications/VieKeys.app}"
PREDECESSOR_LABEL="com.centopw.viekeys.daemon"
# The old app's own bundle id. GOKEYS_OLD_APP is a path the person can point
# anywhere, so the path is only where the previous name lived; the bundle that
# may be trashed is the one whose Info.plist says it is this app.
PREDECESSOR_BUNDLE_ID="com.centopw.viekeys"
PREDECESSOR_SUPPORT="$HOME/Library/Application Support/viekeys"
OPEN_APP="${GOKEYS_OPEN:-open}"
# How long the old app's processes get to exit politely before the app is kept.
PREDECESSOR_WAIT_STEPS="${GOKEYS_QUIT_STEPS:-10}"
# Set while retiring: the old app was in use, so goKeys must take its place.
PREDECESSOR_WAS_RUNNING=0
PREDECESSOR_ITEM_ON=0
PREDECESSOR_RETIRED=0

usage() {
  # The header block above; every line of it starts with '#'.
  awk 'NR == 1 { next } /^#/ { sub(/^# ?/, ""); print; next } { exit }' "$0"
}

ADHOC=0
UNINSTALL=0
BUNDLE_DIR=""
while [ $# -gt 0 ]; do
  arg="$1"
  shift
  case "$arg" in
    --ad-hoc) ADHOC=1 ;;
    --bundle)
      BUNDLE_DIR="${1:-}"
      if [ -z "$BUNDLE_DIR" ]; then
        echo "!! --bundle needs a folder (try --help)" >&2
        exit 2
      fi
      shift
      mkdir -p "$BUNDLE_DIR"
      BUNDLE_DIR="$(cd "$BUNDLE_DIR" && pwd)"
      ;;
    --uninstall) UNINSTALL=1 ;;
    -h | --help) usage; exit 0 ;;
    *)
      echo "!! unknown argument: $arg (try --help)" >&2
      exit 2
      ;;
  esac
done
if [ "${GOKEYS_ALLOWADHOC:-0}" = "1" ]; then
  ADHOC=1
fi

# The two binaries at the exact installed path, and a regex that matches only
# them. Never a broad name: `pgrep -f gokeysd` would hit target/release, a test
# bundle or another user's copy.
SETTINGS_PATH="$TARGET_APP/Contents/MacOS/gokeys-settings"
DAEMON_PATH="$TARGET_APP/Contents/MacOS/gokeysd"

# Escape a literal path for `pgrep -f`, anchored at the start.
path_regex() {
  printf '^%s' "$(printf '%s' "$1" | sed 's/[][\.^$*+?(){}|\\]/\\&/g')"
}

# A comparable form of a path: realpath resolves symlinks and "//" when it is
# there; when it is not (or the path no longer exists) trailing slashes are
# dropped, which is all a string comparison can honestly do.
path_key() {
  local path="$1" resolved
  if resolved="$(realpath "$path" 2>/dev/null)" && [ -n "$resolved" ]; then
    printf '%s\n' "$resolved"
    return 0
  fi
  while [ "${path%/}" != "$path" ]; do
    path="${path%/}"
  done
  printf '%s\n' "${path:-/}"
}

same_path() {
  [ "$(path_key "$1")" = "$(path_key "$2")" ]
}

# Stop the copies living at exactly those two paths, or fail saying so.
# Shared by install (the swap must not run under a live old bundle) and uninstall
# (a daemon that is not the job's keeps the tap and the menu item even with its
# app deleted).
quit_copies_at_target() {
  local settings_re daemon_re settings_pids daemon_pids pid
  settings_re="$(path_regex "$SETTINGS_PATH")"
  daemon_re="$(path_regex "$DAEMON_PATH")"
  settings_pids="$(pgrep -f "$settings_re" || true)"
  daemon_pids="$(pgrep -f "$daemon_re" || true)"
  if [ -z "$settings_pids" ] && [ -z "$daemon_pids" ]; then
    return 0
  fi
  echo "==> quitting running copies at ${TARGET_APP}"
  for pid in $settings_pids $daemon_pids; do
    echo "    kill ${pid}  $(ps -o comm= -p "$pid" 2>/dev/null || echo '(gone)')"
    kill "$pid" 2>/dev/null || true
  done
  for _ in 1 2 3 4 5; do
    if ! pgrep -f "$settings_re" >/dev/null 2>&1 && ! pgrep -f "$daemon_re" >/dev/null 2>&1; then
      return 0
    fi
    sleep 1
  done
  if pgrep -f "$settings_re" >/dev/null 2>&1; then
    echo "!! a running ${APP_NAME} window did not exit (${settings_pids})." >&2
  fi
  if pgrep -f "$daemon_re" >/dev/null 2>&1; then
    echo "!! the running gokeysd did not exit (${daemon_pids}); it still owns the tap." >&2
  fi
  return 1
}

# The job and both plists, without the bundle's help (an older daemon does not
# know `remove-login-item`, and a failed call must not leave a job behind).
remove_job_by_hand() {
  launchctl bootout "gui/$(id -u)/$LABEL" 2>/dev/null || true
  # `|| true`: under `set -e` a failing `rm` would end the script here, and the
  # caller's "was kept, and why" message would never be printed (`#203` item 3).
  # The caller checks both paths afterwards and decides.
  rm -f "$HOME/Library/LaunchAgents/$LABEL.plist" \
    "$HOME/Library/Application Support/gokeys/$LABEL.plist" 2>/dev/null || true
}

# Processes running from inside the old app's bundle: its engine and its window.
# Only those, by the executable's own path — never a broad name match. An engine
# started from a relative path is not chased here: goKeys sees it through the
# old engine's lock and keeps its tap off with the notice until it quits.
predecessor_pids() {
  local pattern pid command
  pattern="$(path_regex "$PREDECESSOR_APP")/"
  for pid in $(pgrep -f "$pattern" 2>/dev/null || true); do
    command="$(ps -o command= -p "$pid" 2>/dev/null || true)"
    case "$command" in
      "$PREDECESSOR_APP"/*) echo "$pid" ;;
    esac
  done
}

# Ask the old app's processes to quit and make sure they did.
#
# Moving a bundle out from under a live engine leaves the engine holding the tap
# with no app left to quit it, and goKeys paused behind it: the person's keyboard
# would be dead and nothing on screen would say why.
stop_predecessor_copies() {
  local pids pid waited
  pids="$(predecessor_pids | tr '\n' ' ')"
  if [ -z "${pids// /}" ]; then
    return 0
  fi
  echo "==> quitting copies of ${PREDECESSOR_APP}: ${pids}"
  for pid in $pids; do
    kill "$pid" 2>/dev/null || true
  done
  waited=0
  while [ "$waited" -lt "$PREDECESSOR_WAIT_STEPS" ]; do
    if [ -z "$(predecessor_pids)" ]; then
      echo "    all copies exited"
      return 0
    fi
    sleep 0.5
    waited=$((waited + 1))
  done
  echo "!! still running from ${PREDECESSOR_APP}: $(predecessor_pids | tr '\n' ' ')" >&2
  return 1
}

# Is the bundle at $PREDECESSOR_APP really the old app? Only its Info.plist can
# say: GOKEYS_OLD_APP is a path the person can point anywhere, so the path is
# not proof. PlistBuddy, never a grep, because an Info.plist may be binary. An
# unreadable plist is not the old app either: keep that bundle and say why.
predecessor_is_old_app() {
  local info="$PREDECESSOR_APP/Contents/Info.plist" id
  if [ ! -f "$info" ]; then
    echo "!! kept ${PREDECESSOR_APP}: no readable Info.plist, so it is not the old app." >&2
    return 1
  fi
  id="$(/usr/libexec/PlistBuddy -c 'Print :CFBundleIdentifier' "$info" 2>/dev/null || true)"
  if [ -z "$id" ]; then
    echo "!! kept ${PREDECESSOR_APP}: no readable Info.plist, so it is not the old app." >&2
    return 1
  fi
  if [ "$id" != "$PREDECESSOR_BUNDLE_ID" ]; then
    echo "!! kept ${PREDECESSOR_APP}: it is ${id}, not the old app (${PREDECESSOR_BUNDLE_ID})." >&2
    return 1
  fi
  return 0
}

# Retire the app this one replaced, after the new app is in place and verified.
#
# Its job must not survive the move: launchd would start a second engine at the
# next login, and two engines on one keyboard type every letter twice. So: stop
# the job, stop whatever is running from the bundle (engine and window), and only
# then move the bundle to the Trash, where the person can still recover it. The
# old folder in Application Support is left untouched.
#
# A failure here is reported and never undoes a good install: at that point the
# new app is verified and running. The caller decides what to say.
retire_predecessor() {
  local trash dest name n
  # GOKEYS_OLD_APP is the person's to set; if it names the app this install just
  # put in place, the move below would trash the working app and still report
  # success. Nothing is retired then (status 2: the caller does not call that a
  # failure), and the warning is printed once, here.
  if same_path "$PREDECESSOR_APP" "$TARGET_APP"; then
    echo "!! GOKEYS_OLD_APP names the app goKeys just installed (${TARGET_APP}); kept it, nothing retired." >&2
    return 2
  fi
  if [ -e "$HOME/Library/LaunchAgents/$PREDECESSOR_LABEL.plist" ] ||
    [ -e "$PREDECESSOR_SUPPORT/$PREDECESSOR_LABEL.plist" ]; then
    PREDECESSOR_ITEM_ON=1
  fi
  if [ -n "$(predecessor_pids)" ]; then
    PREDECESSOR_WAS_RUNNING=1
  fi
  if [ ! -e "$PREDECESSOR_APP" ] &&
    [ "$PREDECESSOR_ITEM_ON" = "0" ] &&
    [ "$PREDECESSOR_WAS_RUNNING" = "0" ]; then
    return 0
  fi
  echo "==> retiring the old app (${PREDECESSOR_APP})"
  launchctl bootout "gui/$(id -u)/$PREDECESSOR_LABEL" 2>/dev/null || true
  # The job's exit is not the engine's exit: a copy started by opening the app
  # outlives both the job and its bundle.
  if ! stop_predecessor_copies; then
    echo "!! ${PREDECESSOR_APP} was kept: its engine still runs (pids above)." >&2
    return 1
  fi
  rm -f "$HOME/Library/LaunchAgents/$PREDECESSOR_LABEL.plist" \
    "$PREDECESSOR_SUPPORT/$PREDECESSOR_LABEL.plist" 2>/dev/null || true
  if [ -e "$HOME/Library/LaunchAgents/$PREDECESSOR_LABEL.plist" ] ||
    [ -e "$PREDECESSOR_SUPPORT/$PREDECESSOR_LABEL.plist" ]; then
    echo "!! the VieKeys launchd job could not be removed; it will start beside goKeys." >&2
    return 1
  fi
  if [ ! -e "$PREDECESSOR_APP" ]; then
    echo "    no ${PREDECESSOR_APP} to move"
    return 0
  fi
  # The old launchd job was still stopped and its plists removed above: those are
  # keyed by PREDECESSOR_LABEL, not by a path, and the old app's job must not
  # survive this install. Only the bundle at this path is left alone, because
  # its Info.plist says it is not the old app.
  if ! predecessor_is_old_app; then
    return 0
  fi
  trash="$HOME/.Trash"
  mkdir -p "$trash"
  name="$(basename "$PREDECESSOR_APP")"
  dest="$trash/$name"
  n=1
  while [ -e "$dest" ]; do
    dest="$trash/$n $name"
    n=$((n + 1))
  done
  if ! mv "$PREDECESSOR_APP" "$dest"; then
    echo "!! could not move ${PREDECESSOR_APP} to the Trash; it is still installed." >&2
    return 1
  fi
  echo "    moved ${PREDECESSOR_APP} to ${dest}"
}

# Start goKeys in the old app's place: through launchd when the login item is
# the setting, by opening the app otherwise.
start_gokeys() {
  local agent="" candidate
  for candidate in \
    "$HOME/Library/LaunchAgents/$LABEL.plist" \
    "$HOME/Library/Application Support/gokeys/$LABEL.plist"; do
    if [ -e "$candidate" ]; then
      agent="$candidate"
      break
    fi
  done
  if [ -n "$agent" ]; then
    echo "==> starting goKeys through launchd"
    if launchctl bootstrap "gui/$(id -u)" "$agent" 2>/dev/null; then
      return 0
    fi
    if launchctl kickstart "gui/$(id -u)/$LABEL" 2>/dev/null; then
      return 0
    fi
  fi
  echo "==> starting ${TARGET_APP}"
  if ! "$OPEN_APP" -a "$TARGET_APP"; then
    echo "!! could not start ${TARGET_APP}; open it from Finder." >&2
  fi
}

# --uninstall: remove the job BEFORE the bundle, because the daemon inside it
# is the only thing that knows both places its plist can be; then stop any copy
# running from the exact path (a plain `run` daemon is not the job's process);
# only then delete the bundle. The person's documents (config, macros, per-app
# table) live in Application Support and are kept: uninstalling the app is not
# the same as throwing that work away.
if [ "$UNINSTALL" = "1" ]; then
  DAEMON_IN_APP="$DAEMON_PATH"
  if [ -x "$DAEMON_IN_APP" ]; then
    if ! "$DAEMON_IN_APP" remove-login-item; then
      echo "!! the installed daemon could not remove the login item; doing it by hand" >&2
      remove_job_by_hand
    fi
  else
    remove_job_by_hand
  fi
  LEFT=""
  for plist in "$HOME/Library/LaunchAgents/$LABEL.plist" \
    "$HOME/Library/Application Support/gokeys/$LABEL.plist"; do
    if [ -e "$plist" ]; then
      LEFT="$LEFT $plist"
    fi
  done
  if [ -n "$LEFT" ]; then
    # The job would start a binary that no longer exists and restart it on every
    # crash, so the app stays until the job is really gone.
    echo "!! could not remove:$LEFT" >&2
    echo "!! ${TARGET_APP} was kept; remove those files (a job that starts a missing binary loops)" >&2
    exit 1
  fi
  # A copy that will not stop keeps the app too: deleting the bundle under a
  # live daemon leaves it holding the tap with no app left to grant it to.
  if ! quit_copies_at_target; then
    echo "!! ${TARGET_APP} was kept: a copy from it is still running (pids above)." >&2
    echo "!! Stop it, then run --uninstall again." >&2
    exit 1
  fi
  if [ -e "$TARGET_APP" ]; then
    rm -rf "$TARGET_APP"
    echo "==> removed $TARGET_APP"
  else
    echo "==> $TARGET_APP was not installed"
  fi
  echo "    settings, gõ tắt and the per-app table were kept in ~/Library/Application Support/gokeys"
  exit 0
fi

# The version lives in one place: [workspace.package] version in Cargo.toml.
workspace_version() {
  awk '
    /^\[workspace\.package\]/ { in_pkg = 1; next }
    /^\[/ { in_pkg = 0 }
    in_pkg && /^[[:space:]]*version[[:space:]]*=/ {
      line = $0
      sub(/^[^=]*=[[:space:]]*"/, "", line)
      sub(/".*$/, "", line)
      print line
      exit
    }
  ' "$1"
}

APP_VERSION="$(workspace_version "$REPO/Cargo.toml")"
case "$APP_VERSION" in
  "" | *[!0-9A-Za-z.+-]*)
    echo "!! cannot read [workspace.package] version from $REPO/Cargo.toml" >&2
    exit 1
    ;;
esac

if [ "$PROFILE" = "release" ]; then
  CARGO_PROFILE_FLAG="--release"
else
  CARGO_PROFILE_FLAG=""
fi
BIN_DIR="$REPO/target/$PROFILE"
SETTINGS_BIN="$BIN_DIR/gokeys-settings"
DAEMON_BIN="$BIN_DIR/gokeysd"

echo "==> building (${PROFILE}, v${APP_VERSION}): window + daemon"
cd "$REPO"
if [ -n "$BUNDLE_DIR" ]; then
  # A download has to run on both kinds of Mac; an install only on this one.
  export MACOSX_DEPLOYMENT_TARGET="$MIN_MACOS"
  for triple in aarch64-apple-darwin x86_64-apple-darwin; do
    cargo build $CARGO_PROFILE_FLAG --locked --target "$triple" -p gokeys-settings --features tauri-app
    cargo build $CARGO_PROFILE_FLAG --locked --target "$triple" -p gokeys-daemon
  done
  mkdir -p "$BIN_DIR"
  for bin in gokeys-settings gokeysd; do
    lipo -create -output "$BIN_DIR/$bin" \
      "$REPO/target/aarch64-apple-darwin/$PROFILE/$bin" \
      "$REPO/target/x86_64-apple-darwin/$PROFILE/$bin"
  done
else
cargo build $CARGO_PROFILE_FLAG -p gokeys-settings --features tauri-app
cargo build $CARGO_PROFILE_FLAG -p gokeys-daemon
fi

for f in "$SETTINGS_BIN" "$DAEMON_BIN"; do
  if [ ! -x "$f" ]; then
    echo "!! binary missing or not executable: $f" >&2
    exit 1
  fi
done

WORK="$(mktemp -d "${TMPDIR:-/tmp}/gokeys-install.XXXXXX")"
STAGE=""
OLD_APP=""
BAD_APP=""
# What the new app was verified as, so the after-swap check is the same check.
NEW_CDHASH=""

# The app must never disappear because the install was interrupted between the
# two renames. So: never delete the old copy while the target is missing, and
# put it back instead. This runs on EXIT, which includes Ctrl-C and `exit`.
cleanup() {
  status=$?
  if [ -n "$OLD_APP" ] && [ -e "$OLD_APP" ]; then
    if [ -e "$TARGET_APP" ]; then
      # The swap completed: the old copy is no longer needed.
      rm -rf "$OLD_APP"
    else
      # Interrupted mid-swap: the target is gone but its predecessor is not.
      if mv "$OLD_APP" "$TARGET_APP" 2>/dev/null; then
        echo "!! install was interrupted mid-swap; restored the previous ${TARGET_APP}." >&2
      else
        echo "!! install was interrupted mid-swap and the previous app could not be" >&2
        echo "!! restored automatically. It is still here: ${OLD_APP}" >&2
        echo "!! Move it back by hand: mv \"${OLD_APP}\" \"${TARGET_APP}\"" >&2
      fi
    fi
  fi
  if [ -n "$STAGE" ] && [ -e "$STAGE" ]; then rm -rf "$STAGE"; fi
  if [ -n "$BAD_APP" ] && [ -e "$BAD_APP" ]; then rm -rf "$BAD_APP"; fi
  rm -rf "$WORK"
  exit "$status"
}
trap cleanup EXIT

NEW_APP="$WORK/${APP_NAME}.app"
mkdir -p "$NEW_APP/Contents/MacOS" "$NEW_APP/Contents/Resources"
# The app icon, built from `apps/settings/icons/logo.svg` (`SPEC.md` §1): the
# .icns is the source of every size Finder, the Dock and the About box draw.
cp "$REPO/apps/settings/icons/icon.icns" "$NEW_APP/Contents/Resources/${APP_NAME}.icns"

cat > "$NEW_APP/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleName</key><string>${APP_NAME}</string>
  <key>CFBundleDisplayName</key><string>${APP_NAME}</string>
  <key>CFBundleIdentifier</key><string>${BUNDLE_ID}</string>
  <key>CFBundleExecutable</key><string>gokeys-settings</string>
  <key>CFBundleIconFile</key><string>${APP_NAME}.icns</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>${APP_VERSION}</string>
  <key>CFBundleVersion</key><string>${APP_VERSION}</string>
  <key>LSMinimumSystemVersion</key><string>${MIN_MACOS}</string>
  <key>LSApplicationCategoryType</key><string>public.app-category.utilities</string>
  <key>LSUIElement</key><true/>
  <key>NSHumanReadableCopyright</key><string>goKeys</string>
</dict>
</plist>
PLIST

cp "$SETTINGS_BIN" "$NEW_APP/Contents/MacOS/gokeys-settings"
cp "$DAEMON_BIN" "$NEW_APP/Contents/MacOS/gokeysd"
cp "$REPO/LICENSE" "$NEW_APP/Contents/Resources/LICENSE"
# The word list inside gokeysd is CC-BY-SA: its credit travels with it.
cp "$REPO/crates/gokeys-smart/NOTICE" "$NEW_APP/Contents/Resources/NOTICE"
chmod +x "$NEW_APP/Contents/MacOS/gokeys-settings" "$NEW_APP/Contents/MacOS/gokeysd"
if [ -d "$REPO/apps/settings/icons" ]; then
  cp -R "$REPO/apps/settings/icons/." "$NEW_APP/Contents/Resources/"
fi

# A stable identity keeps the Accessibility grant across rebuilds: an ad-hoc
# signature is the binary hash, so every rebuild is a new app to TCC and the
# switch stays ON while the tap dies. scripts/dev-signing.sh creates the
# identity. Without it we refuse to install unless ad-hoc was asked for.
if security find-certificate -c "$IDENTITY" >/dev/null 2>&1; then
  echo "==> signing as ${IDENTITY}"
  codesign --force --deep --sign "$IDENTITY" --timestamp=none "$NEW_APP"
elif [ "$ADHOC" = "1" ]; then
  echo "!! --------------------------------------------------------------------" >&2
  echo "!! AD-HOC SIGNING: no identity named '${IDENTITY}' in the keychain." >&2
  echo "!! An ad-hoc signature is the binary hash, so the NEXT rebuild is a new" >&2
  echo "!! app to TCC: Accessibility and Input Monitoring die while their switches" >&2
  echo "!! still read ON. Fine for a local smoke test, not for daily typing." >&2
  echo "!! Run scripts/dev-signing.sh once for a grant that survives a rebuild." >&2
  echo "!! --------------------------------------------------------------------" >&2
  codesign --force --deep --sign - --timestamp=none "$NEW_APP"
else
  echo "!! no code-signing identity named '${IDENTITY}' in the keychain." >&2
  echo "!! Without a stable identity the Accessibility grant dies on every rebuild," >&2
  echo "!! which looks like 'granted but dead'. Nothing was installed;" >&2
  echo "!! ${TARGET_APP} is unchanged. Fix one of:" >&2
  echo "!!   scripts/dev-signing.sh                  # create '${IDENTITY}' (recommended)" >&2
  echo "!!   GOKEYS_SIGN_ID=<identity> scripts/install-macos.sh   # use another one" >&2
  echo "!!   scripts/install-macos.sh --ad-hoc       # ad-hoc now, grant dies on rebuild" >&2
  exit 1
fi

# Everything the installer promises about the new bundle, checked before the
# installed app is disturbed at all.
verify_bundle() {
  app="$1"
  echo "==> verifying ${app}"
  if ! codesign --verify --deep --strict --verbose=2 "$app" 2>&1 | sed 's/^/    /'; then
    echo "!! codesign --verify --deep --strict failed for ${app}" >&2
    return 1
  fi
  got_id="$(/usr/libexec/PlistBuddy -c 'Print :CFBundleIdentifier' "$app/Contents/Info.plist" 2>/dev/null)" || got_id=""
  if [ "$got_id" != "$BUNDLE_ID" ]; then
    echo "!! bundle id is '${got_id}', expected '${BUNDLE_ID}'" >&2
    return 1
  fi
  got_ver="$(/usr/libexec/PlistBuddy -c 'Print :CFBundleShortVersionString' "$app/Contents/Info.plist" 2>/dev/null)" || got_ver=""
  if [ "$got_ver" != "$APP_VERSION" ]; then
    echo "!! version is '${got_ver}', expected '${APP_VERSION}' from Cargo.toml" >&2
    return 1
  fi
  for bin in gokeys-settings gokeysd; do
    if [ ! -x "$app/Contents/MacOS/$bin" ]; then
      echo "!! missing or not executable: ${app}/Contents/MacOS/${bin}" >&2
      return 1
    fi
  done
  if [ ! -s "$app/Contents/Resources/${APP_NAME}.icns" ]; then
    echo "!! missing app icon: ${app}/Contents/Resources/${APP_NAME}.icns" >&2
    return 1
  fi
  cdhash="$(codesign -d --verbose=4 "$app" 2>&1 | awk -F= '/^CDHash=/{print $2; exit}')"
  if [ -z "$cdhash" ]; then
    echo "!! no CDHash reported by codesign for ${app}" >&2
    return 1
  fi
  echo "    bundle id ${got_id}, version ${got_ver}, cdhash ${cdhash}"
}

verify_bundle "$NEW_APP" || { echo "!! new bundle is not installable; nothing was installed." >&2; exit 1; }

if [ -n "$BUNDLE_DIR" ]; then
  if [ -e "$BUNDLE_DIR/${APP_NAME}.app" ]; then
    echo "!! ${BUNDLE_DIR}/${APP_NAME}.app already exists; nothing was written." >&2
    exit 1
  fi
  ditto "$NEW_APP" "$BUNDLE_DIR/${APP_NAME}.app"
  echo "==> bundled ${BUNDLE_DIR}/${APP_NAME}.app ($(lipo -archs "$BUNDLE_DIR/${APP_NAME}.app/Contents/MacOS/gokeysd"))"
  exit 0
fi

SETTINGS_WAS_RUNNING=0
DAEMON_WAS_RUNNING=0
if pgrep -f "$(path_regex "$SETTINGS_PATH")" >/dev/null 2>&1; then SETTINGS_WAS_RUNNING=1; fi
if pgrep -f "$(path_regex "$DAEMON_PATH")" >/dev/null 2>&1; then DAEMON_WAS_RUNNING=1; fi

# Only the copies living at the exact installed paths: never by broad name,
# never a substring match that could hit target/release or a test bundle.
if ! quit_copies_at_target; then
  # A daemon that will not exit still owns the tap and the old bundle's
  # binaries. Swapping under it leaves one app running from two bundles.
  echo "!! nothing was installed." >&2
  exit 1
fi

# Stage beside the target (same filesystem), then swap by rename. The installed
# app is never deleted first: until the rename succeeds it stays where it is.
mkdir -p "$TARGET_DIR"
STAGE="$TARGET_DIR/.${TARGET_NAME}.new.$$"
OLD_APP="$TARGET_DIR/.${TARGET_NAME}.old.$$"
echo "==> staging ${STAGE}"
rm -rf "$STAGE" "$OLD_APP"
if ! cp -R "$NEW_APP" "$STAGE"; then
  echo "!! could not copy the new bundle next to ${TARGET_APP}; nothing was installed." >&2
  STAGE=""
  exit 1
fi
if ! verify_bundle "$STAGE"; then
  echo "!! the staged copy failed verification; ${TARGET_APP} is unchanged." >&2
  exit 1
fi

echo "==> swapping into place"
HAD_OLD=0
if [ -e "$TARGET_APP" ]; then
  HAD_OLD=1
  if ! mv "$TARGET_APP" "$OLD_APP"; then
    echo "!! could not move the old app aside; ${TARGET_APP} is unchanged." >&2
    OLD_APP=""
    exit 1
  fi
fi
# From here to the next successful `mv` the target does not exist, which is why
# `cleanup` restores OLD_APP instead of deleting it.
if ! mv "$STAGE" "$TARGET_APP"; then
  echo "!! could not move the new bundle into ${TARGET_APP}." >&2
  if [ "$HAD_OLD" = "1" ] && [ -e "$OLD_APP" ]; then
    if mv "$OLD_APP" "$TARGET_APP"; then
      echo "    the previous app is back in place." >&2
      OLD_APP=""
    else
      echo "!! could not restore the previous app; it is still here: ${OLD_APP}" >&2
      echo "!! Move it back by hand: mv \"${OLD_APP}\" \"${TARGET_APP}\"" >&2
      STAGE=""
      exit 1
    fi
  fi
  STAGE=""
  exit 1
fi
STAGE=""

if ! verify_bundle "$TARGET_APP"; then
  echo "!! the installed bundle failed verification; rolling back." >&2
  BAD_APP="$TARGET_DIR/.${TARGET_NAME}.bad.$$"
  mv "$TARGET_APP" "$BAD_APP" || true
  if [ -e "$OLD_APP" ]; then
    if mv "$OLD_APP" "$TARGET_APP"; then
      OLD_APP=""
    else
      echo "!! could not restore the previous app; it is still here: ${OLD_APP}" >&2
      echo "!! Move it back by hand: mv \"${OLD_APP}\" \"${TARGET_APP}\"" >&2
      exit 1
    fi
  fi
  exit 1
fi

# Only now, with the new app verified in place, may the old copy go.
if [ -n "$OLD_APP" ] && [ -e "$OLD_APP" ]; then
  rm -rf "$OLD_APP"
fi
OLD_APP=""

# Same moment, same reason: the previous name's app and its job are retired only
# now, so a refused or half-finished install never leaves the person without the
# app they had. A failure is a warning, not a rollback: goKeys itself is good.
if retire_predecessor; then
  PREDECESSOR_RETIRED=1
else
  RETIRE_STATUS=$?
  # Status 2: GOKEYS_OLD_APP named the installed app. retire_predecessor already
  # warned, and there is nothing left to remove.
  if [ "$RETIRE_STATUS" != "2" ]; then
    echo "!! ${PREDECESSOR_APP} was left in place; remove it by hand." >&2
  fi
fi

if [ "$SETTINGS_WAS_RUNNING" = "1" ]; then
  echo "==> reopening ${TARGET_APP}"
  open -a "$TARGET_APP" || echo "!! could not reopen ${TARGET_APP}; open it from Finder." >&2
elif [ "$DAEMON_WAS_RUNNING" = "1" ]; then
  # Start it THROUGH launchd when the login item exists, so a crash after this
  # install is restarted by KeepAlive instead of staying dead until the next
  # login. A plain `nohup` has no job object behind it.
  # The job's plist lives in LaunchAgents when "khởi động cùng máy" is on, and in
  # goKeys' own folder when it is off (crash recovery without starting at
  # login). Either one is the job that must start the daemon.
  AGENT=""
  for candidate in \
    "$HOME/Library/LaunchAgents/$LABEL.plist" \
    "$HOME/Library/Application Support/gokeys/$LABEL.plist"; do
    if [ -e "$candidate" ]; then
      AGENT="$candidate"
      break
    fi
  done
  STARTED=0
  if [ -n "$AGENT" ]; then
    echo "==> restarting the daemon through launchd"
    if launchctl bootstrap "gui/$(id -u)" "$AGENT" 2>/dev/null; then
      STARTED=1
    elif launchctl kickstart "gui/$(id -u)/com.centopw.gokeys.daemon" 2>/dev/null; then
      STARTED=1
    fi
  fi
  if [ "$STARTED" = "0" ]; then
    echo "==> restarting the daemon (no job plist; one crash stops typing)"
    nohup "$DAEMON_PATH" run >/dev/null 2>&1 &
    disown 2>/dev/null || true
  fi
elif [ "$PREDECESSOR_RETIRED" = "1" ] &&
  { [ "$PREDECESSOR_WAS_RUNNING" = "1" ] || [ "$PREDECESSOR_ITEM_ON" = "1" ]; }; then
  # The person was typing with the old app, or had it start at login: goKeys
  # takes that place now, instead of leaving them with no engine at all.
  start_gokeys
fi

echo
echo "==> installed"
echo "    bundle id : ${BUNDLE_ID}"
echo "    app       : ${TARGET_APP}"
echo "    window    : ${SETTINGS_PATH}"
echo "    daemon    : ${DAEMON_PATH}"
echo "    version   : ${APP_VERSION}"
echo "    cdhash    : $(codesign -d --verbose=4 "$TARGET_APP" 2>&1 | awk -F= '/^CDHash=/{print $2; exit}')"
echo
echo "next:"
echo "  \"${DAEMON_PATH}\" --check        # permission states, no tap"
echo "  open -a \"${TARGET_APP}\"          # run it (menu-bar style, no Dock icon)"
echo "  scripts/verify-macos.sh          # end-to-end health check"
echo
echo "Accessibility must be granted to ${APP_NAME}.app (not to a target/ binary)."
echo "Grant once, then do not rebuild, or re-grant: tccutil reset Accessibility ${BUNDLE_ID}"
