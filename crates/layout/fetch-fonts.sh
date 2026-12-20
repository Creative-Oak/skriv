#!/bin/sh
# Put the fonts skriv lays out with into crates/layout/fonts and check them
# against fonts.sha256 (layout depends on the exact bytes).
#
# Families:
#   - Liberation 2.1.5 (Serif, Sans, Mono — SIL OFL 1.1; Times/Arial/Courier-metric)
#   - Carlito 20230309 (SIL OFL 1.1; Calibri-metric)
#   - Caladea 20200211 (Apache 2.0; Cambria-metric)
#
# `--deb` downloads the pinned Ubuntu packages (each hash-checked) and extracts
# their TTF files using dpkg-deb or ar and tar:
#   crates/layout/fetch-fonts.sh --deb
set -e
here="$(cd "$(dirname "$0")" && pwd)"
mkdir -p "$here/fonts"
verify() {
  if command -v sha256sum >/dev/null; then sha256sum -c "$1"; else shasum -a 256 -c "$1"; fi
}
if [ "$1" = "--deb" ]; then
  tmp="$(mktemp -d)"
  trap 'rm -rf "$tmp"' EXIT
  mkdir -p "$tmp/all"
  fetch_deb() {
    url="$1"; sha="$2"; name="$3"
    curl -fsSL --retry 3 -o "$tmp/$name" "$url"
    echo "$sha  $tmp/$name" | verify -
    mkdir -p "$tmp/x_$name"
    if command -v dpkg-deb >/dev/null; then
      dpkg-deb -x "$tmp/$name" "$tmp/x_$name"
    else
      for dt in $(ar t "$tmp/$name" | grep '^data\.tar'); do
        ar p "$tmp/$name" "$dt" | tar -xf - -C "$tmp/x_$name"
      done
    fi
    find "$tmp/x_$name" -name '*.ttf' -exec cp {} "$tmp/all/" \;
  }
  fetch_deb \
    https://archive.ubuntu.com/ubuntu/pool/main/f/fonts-liberation/fonts-liberation_2.1.5-3_all.deb \
    065c2ab1abc9108b17d401016dc594b79750904390f095845c93bb06e1153acc \
    liberation.deb
  fetch_deb \
    https://archive.ubuntu.com/ubuntu/pool/universe/f/fonts-crosextra-carlito/fonts-crosextra-carlito_20230309-2_all.deb \
    c238087a909a4f1d1c5c1a5e1ed42ab9cb522f09ea2715e8deab6ee2751b9a01 \
    carlito.deb
  fetch_deb \
    https://archive.ubuntu.com/ubuntu/pool/universe/f/fonts-crosextra-caladea/fonts-crosextra-caladea_20200211-2_all.deb \
    1a85651d71331a0e07dafa5d54e9aa54b445c29ae0dacb8c7cd224b1b7baaf82 \
    caladea.deb
  set -- "$tmp/all"
fi
for f in $(cut -d' ' -f3 "$here/fonts.sha256"); do
  for d in "$1" /usr/share/fonts/truetype/liberation /usr/share/fonts/truetype/crosextra \
           "$HOME/Library/Fonts" /Library/Fonts "$here/../../prototypes/layout/fonts"; do
    if [ -n "$d" ] && [ -f "$d/$f" ]; then cp "$d/$f" "$here/fonts/$f"; break; fi
  done
  [ -f "$here/fonts/$f" ] || { echo "not found: $f" >&2; exit 1; }
done
cd "$here/fonts"
verify ../fonts.sha256
