#!/usr/bin/env python3
# This Source Code Form is subject to the terms of the Mozilla Public
# License, v. 2.0. If a copy of the MPL was not distributed with this
# file, You can obtain one at https://mozilla.org/MPL/2.0/.
#
# Edit round trip through LibreOffice: skriv's editor types into, splits and
# joins paragraphs in every ODT in a directory and saves it
# (crates/editor/examples/stress.rs); LibreOffice then opens each saved file
# and exports its text. Every typed marker must be there, and LibreOffice
# must open every file.
#
# Usage: python3 -I fidelity/scripts/edit_roundtrip.py <dir> [--out DIR]
# Needs: LibreOffice ($SKRIV_SOFFICE or `soffice`) and the layout fonts.

import argparse
import json
import os
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
MARK = "ÆØÅskriv"
ROW_MARK = "RÆKKEskriv"


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("dir")
    ap.add_argument("--out", default=str(ROOT / "fidelity/reports/edit-roundtrip"))
    args = ap.parse_args()
    soffice = os.environ.get("SKRIV_SOFFICE", "soffice")
    out = Path(args.out)
    saved = out / "saved"
    txt = out / "txt"
    for d in (saved, txt):
        shutil.rmtree(d, ignore_errors=True)
        d.mkdir(parents=True)

    run = subprocess.run(
        ["cargo", "run", "-q", "--release", "-p", "skriv-editor", "--example", "stress", "--",
         args.dir, str(saved)],
        cwd=ROOT, check=True, capture_output=True, text=True,
    )
    rows = [json.loads(line) for line in run.stdout.splitlines() if line.startswith("{")]
    files = sorted(saved.glob("*.odt"))
    profile = Path(tempfile.mkdtemp(prefix="skriv-lo-profile-"))
    try:
        for i in range(0, len(files), 40):
            batch = files[i : i + 40]
            subprocess.run(
                [soffice, f"-env:UserInstallation={profile.as_uri()}", "--headless",
                 "--convert-to", "txt:Text (encoded):UTF8", "--outdir", str(txt), *map(str, batch)],
                capture_output=True, timeout=120 + 10 * len(batch),
            )
            print(f"  LibreOffice: {min(i + 40, len(files))}/{len(files)}", file=sys.stderr)
    finally:
        shutil.rmtree(profile, ignore_errors=True)

    version = subprocess.run([soffice, "--version"], capture_output=True, text=True).stdout.strip()
    edited = [r for r in rows if "untouched" in r]
    not_opened, missing = [], []
    for r in edited:
        t = txt / (Path(r["file"]).stem + ".txt")
        if not t.exists():
            not_opened.append(r["file"])
            continue
        found = t.read_text(encoding="utf-8", errors="replace").count(MARK)
        if found < r["typed"]:
            missing.append((r["file"], r["typed"], found))
    # Paragraphs made a bulleted list must start with a bullet in
    # LibreOffice's text export.
    lists_ok, lists_bad = 0, []
    for r in edited:
        t = txt / (Path(r["file"]).stem + ".txt")
        if not r.get("listed") or not t.exists():
            continue
        norm = lambda x: " ".join(x.split())  # noqa: E731
        lines = [norm(x) for x in t.read_text(encoding="utf-8", errors="replace").splitlines()]
        good = all(
            any(norm(o) in line and line.startswith("•") for line in lines)
            for o in r["listed"]
        )
        if good:
            lists_ok += 1
        else:
            lists_bad.append(r["file"])
    # A row inserted into the first plain table, with a marker in it: skriv
    # finds it on reopening, and LibreOffice's export has the marker.
    rows_tried = [r for r in edited if r.get("row_attempted")]
    rows_added = [r for r in rows_tried if r.get("row_added")]
    rows_found = [r for r in rows_added if r.get("row_found")]
    rows_lo = 0
    for r in rows_added:
        t = txt / (Path(r["file"]).stem + ".txt")
        if t.exists() and ROW_MARK in t.read_text(encoding="utf-8", errors="replace"):
            rows_lo += 1
    typed = sum(r["typed"] for r in edited)
    untouched = [sum(r["untouched"][0] for r in edited), sum(r["untouched"][1] for r in edited)]
    md = [
        "# Edit round trip: skriv edits, LibreOffice reads",
        "",
        f"- LibreOffice: {version}",
        f"- Files: {len(rows)}; edited and saved: {len(edited)};"
        f" skriv could not open: {sum('error' in r for r in rows)};"
        f" panics: {sum('panic' in r for r in rows)}",
        f"- Edits: {typed} insertions, {sum(r['split'] for r in edited)} Enters,"
        f" {sum(r['joined'] for r in edited)} joins, {sum(r.get('bold', 0) for r in edited)}"
        f" made bold, {sum(r.get('items', 0) for r in edited)} new list items",
        f"- Reopened by skriv: {sum(r.get('reopened') or 0 for r in edited)} of {typed}"
        f" insertions found, {sum(r.get('reopened_bold', 0) for r in edited)} of them bold,"
        f" {sum(r.get('reopened_styled', 0) for r in edited)} of {sum(r.get('styled', 0) for r in edited)}"
        f" underlined, red and centred",
        f"- **Rows inserted into the first plain table of {len(rows_tried)} files:"
        f" {len(rows_added)} made; found again by skriv on reopening: {len(rows_found)};"
        f" found by LibreOffice: {rows_lo}**",
        f"- **Untouched elements preserved byte for byte: {untouched[0]} of {untouched[1]}**",
        f"- Offset maps that disagree with the CRDT: {sum(r['maps'] for r in edited)};"
        f" paragraphs not editable (held as opaque blocks):"
        f" {sum(r.get('locked', 0) for r in edited)}",
        f"- **Bulleted lists made by skriv that LibreOffice shows with bullets: {lists_ok} of"
        f" {lists_ok + len(lists_bad)}**",
        f"- **LibreOffice opened {len(edited) - len(not_opened)} of {len(edited)} saved files;"
        f" typed text found in {len(edited) - len(not_opened) - len(missing)}**",
        "",
        "## LibreOffice could not open",
        "",
        *[f"- {f}" for f in not_opened],
        "",
        "## Lists LibreOffice shows without bullets",
        "",
        *[f"- {f}" for f in lists_bad],
        "",
        "## Typed text missing in LibreOffice's reading",
        "",
        *[f"- {f}: typed {a}, found {b}" for f, a, b in missing],
        "",
    ]
    (out / "summary.md").write_text("\n".join(md))
    (out / "report.json").write_text(json.dumps({"libreoffice": version, "rows": rows}, indent=1))
    print("\n".join(md[:10]))


if __name__ == "__main__":
    main()
