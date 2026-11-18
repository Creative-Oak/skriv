#!/bin/sh
# Put the fonts skriv lays out with into crates/layout/fonts and check them
# against fonts.sha256 (layout depends on the exact bytes).
#
# Liberation 2.1.5, SIL OFL 1.1. Looked for in, in order:
#   $1 (a directory), /usr/share/fonts/truetype/liberation (Debian/Ubuntu:
#   apt-get install fonts-liberation), ~/Library/Fonts and /Library/Fonts
#   (macOS: brew install --cask font-liberation), prototypes/layout/fonts.
set -e
here="$(cd "$(dirname "$0")" && pwd)"
mkdir -p "$here/fonts"
for f in $(cut -d' ' -f3 "$here/fonts.sha256"); do
  for d in "$1" /usr/share/fonts/truetype/liberation "$HOME/Library/Fonts" /Library/Fonts \
           "$here/../../prototypes/layout/fonts"; do
    if [ -n "$d" ] && [ -f "$d/$f" ]; then cp "$d/$f" "$here/fonts/$f"; break; fi
  done
  [ -f "$here/fonts/$f" ] || { echo "not found: $f" >&2; exit 1; }
done
cd "$here/fonts"
if command -v sha256sum >/dev/null; then sha256sum -c ../fonts.sha256; else shasum -a 256 -c ../fonts.sha256; fi
