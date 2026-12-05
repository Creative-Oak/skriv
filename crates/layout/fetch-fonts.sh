#!/bin/sh
# Put the fonts skriv lays out with into crates/layout/fonts and check them
# against fonts.sha256 (layout depends on the exact bytes).
#
# Liberation 2.1.5, SIL OFL 1.1. Looked for in, in order:
#   $1 (a directory), /usr/share/fonts/truetype/liberation (Debian/Ubuntu:
#   apt-get install fonts-liberation), ~/Library/Fonts and /Library/Fonts
#   (macOS: brew install --cask font-liberation), prototypes/layout/fonts.
#
# The pinned bytes are those of Ubuntu's and Debian's fonts-liberation
# 1:2.1.5-3. Other builds of 2.1.5 (Homebrew's, a newer distribution's) differ
# in their bytes, and layout depends on them. `--deb` downloads that package
# (itself hash-checked) and takes the fonts from it, so a machine whose own
# fonts differ (CI runners, Docker images) gets the same files (needs curl
# and dpkg-deb, as on Debian and Ubuntu):
#   crates/layout/fetch-fonts.sh --deb
set -e
here="$(cd "$(dirname "$0")" && pwd)"
mkdir -p "$here/fonts"
if [ "$1" = "--deb" ]; then
  deb_url=http://archive.ubuntu.com/ubuntu/pool/main/f/fonts-liberation/fonts-liberation_2.1.5-3_all.deb
  deb_sha=065c2ab1abc9108b17d401016dc594b79750904390f095845c93bb06e1153acc
  tmp="$(mktemp -d)"
  trap 'rm -rf "$tmp"' EXIT
  curl -fsSL --retry 3 -o "$tmp/f.deb" "$deb_url"
  echo "$deb_sha  $tmp/f.deb" | sha256sum -c -
  dpkg-deb -x "$tmp/f.deb" "$tmp/x"
  set -- "$tmp/x/usr/share/fonts/truetype/liberation"
  rm -f "$here"/fonts/*.ttf
fi
for f in $(cut -d' ' -f3 "$here/fonts.sha256"); do
  for d in "$1" /usr/share/fonts/truetype/liberation "$HOME/Library/Fonts" /Library/Fonts \
           "$here/../../prototypes/layout/fonts"; do
    if [ -n "$d" ] && [ -f "$d/$f" ]; then cp "$d/$f" "$here/fonts/$f"; break; fi
  done
  [ -f "$here/fonts/$f" ] || { echo "not found: $f" >&2; exit 1; }
done
cd "$here/fonts"
if command -v sha256sum >/dev/null; then sha256sum -c ../fonts.sha256; else shasum -a 256 -c ../fonts.sha256; fi
