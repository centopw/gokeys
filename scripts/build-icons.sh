#!/usr/bin/env bash
# Build every app-icon size and goKeys.icns from apps/settings/icons/logo.svg.
#
# The SVG is the source (`SPEC.md` §1); the PNGs and the .icns are generated
# and checked in so a build never depends on a rasteriser. Only tools that ship
# with macOS are used: Quick Look renders the SVG once at 1024 px, `sips` scales
# it to each size in the macOS icon set, `iconutil` packs the set.
#
#   scripts/build-icons.sh          # rewrite apps/settings/icons/
#   scripts/build-icons.sh --check  # fail if the checked-in files are stale
#
# 16, 32 and 512 px are the sizes a person actually sees (Finder list, Finder
# icons, Dock and About); look at those after a change.
set -euo pipefail

REPO="$(cd "$(dirname "$0")/.." && pwd)"
ICONS="$REPO/apps/settings/icons"
MODE="write"
for arg in "$@"; do
  case "$arg" in
    --check) MODE="check" ;;
    -h | --help) sed -n '2,15p' "$0" | sed 's/^# \{0,1\}//'; exit 0 ;;
    *)
      echo "!! unknown argument: $arg (try --help)" >&2
      exit 2
      ;;
  esac
done

SOURCE="$ICONS/logo.svg"
[ -s "$SOURCE" ] || {
  echo "!! missing icon source: $SOURCE" >&2
  exit 1
}

WORK="$(mktemp -d "${TMPDIR:-/tmp}/gokeys-icons.XXXXXX")"
trap 'rm -rf "$WORK"' EXIT

# One render at the largest size, then exact resamples from it: every size is
# the same artwork, and no size is a blur of a smaller one.
qlmanage -t -s 1024 -o "$WORK" "$SOURCE" >/dev/null 2>&1 || true
RENDER="$WORK/logo.svg.png"
if [ ! -s "$RENDER" ]; then
  echo "!! Quick Look could not render $SOURCE" >&2
  exit 1
fi

SET="$WORK/goKeys.iconset"
mkdir -p "$SET"
# pixels:name — the names `iconutil` requires.
for pair in \
  16:icon_16x16 32:icon_16x16@2x \
  32:icon_32x32 64:icon_32x32@2x \
  128:icon_128x128 256:icon_128x128@2x \
  256:icon_256x256 512:icon_256x256@2x \
  512:icon_512x512 1024:icon_512x512@2x; do
  size="${pair%%:*}"
  name="${pair#*:}"
  sips -z "$size" "$size" "$RENDER" --out "$SET/$name.png" >/dev/null
done

iconutil -c icns "$SET" -o "$WORK/icon.icns"
cp "$SET/icon_512x512.png" "$WORK/icon.png"

if [ "$MODE" = "check" ]; then
  STALE=""
  for file in "$SET"/*.png "$WORK/icon.icns" "$WORK/icon.png"; do
    base="$(basename "$file")"
    if ! cmp -s "$file" "$ICONS/$base"; then
      STALE="$STALE $base"
    fi
  done
  if [ -n "$STALE" ]; then
    echo "!! icons are stale (or missing):$STALE" >&2
    echo "!! run scripts/build-icons.sh" >&2
    exit 1
  fi
  echo "icons: up to date with logo.svg"
  exit 0
fi

cp "$SET"/*.png "$WORK/icon.icns" "$ICONS/"
for pair in \
  16:icon_16x16 32:icon_16x16@2x \
  32:icon_32x32 64:icon_32x32@2x \
  128:icon_128x128 256:icon_128x128@2x \
  256:icon_256x256 512:icon_256x256@2x \
  512:icon_512x512 1024:icon_512x512@2x; do
  size="${pair%%:*}"
  name="${pair#*:}"
  actual="$(sips -g pixelWidth "$ICONS/$name.png" 2>/dev/null | awk '/pixelWidth/{print $2}')"
  if [ "$actual" != "$size" ]; then
    echo "!! $name came out ${actual:-missing}px, expected ${size}px" >&2
    exit 1
  fi
done
echo "icons: wrote $(ls "$ICONS"/*.png "$ICONS"/icon.icns | wc -l | tr -d ' ') files from logo.svg"
