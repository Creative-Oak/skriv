#!/usr/bin/env python3
# This Source Code Form is subject to the terms of the Mozilla Public
# License, v. 2.0. If a copy of the MPL was not distributed with this
# file, You can obtain one at https://mozilla.org/MPL/2.0/.
#
# Edit round trip through LibreOffice: skriv's editor types into, splits and
# joins paragraphs in every ODT in a directory and saves it
# (crates/editor/examples/stress.rs); LibreOffice then opens each saved file
# and exports its text. Every typed marker must be there, and LibreOffice
# must open every file. Footnote text is not in LibreOffice's text export,
# so files with an inserted or edited footnote are also exported to PDF and
# their text read with poppler's `pdftotext`. A picture is put into every file
# too (a 37 by 23 pixel PNG, a size no picture in LibreOffice's own files has);
# LibreOffice's PDF must list an image of that size (`pdfimages -list`).
#
# Usage: python3 -I fidelity/scripts/edit_roundtrip.py <dir> [--out DIR]
# Needs: LibreOffice ($SKRIV_SOFFICE or `soffice`) and the layout fonts.

import argparse
import json
import os
import re
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
MARK = "ÆØÅskriv"
ROW_MARK = "RÆKKEskriv"
NOTE_MARK = "FODNOTEskriv"
NOTE_EDIT_MARK = "NOTEÆNDRETskriv"
NOTE_BOLD_MARK = "NOTEFEDskriv"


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

    # Files with a footnote inserted or edited: LibreOffice's PDF has the note.
    pdfs = out / "pdf"
    shutil.rmtree(pdfs, ignore_errors=True)
    pdfs.mkdir(parents=True)
    with_notes = [
        saved / r["file"]
        for r in rows
        if r.get("note_added") or r.get("note_edited") or r.get("note_inplace") or r.get("pic_added")
    ]
    profile = Path(tempfile.mkdtemp(prefix="skriv-lo-profile-"))
    try:
        for i in range(0, len(with_notes), 20):
            batch = with_notes[i : i + 20]
            subprocess.run(
                [soffice, f"-env:UserInstallation={profile.as_uri()}", "--headless",
                 "--convert-to", "pdf", "--outdir", str(pdfs), *map(str, batch)],
                capture_output=True, timeout=300 + 20 * len(batch),
            )
            print(f"  LibreOffice (PDF): {min(i + 20, len(with_notes))}/{len(with_notes)}",
                  file=sys.stderr)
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
        # Digits are dropped: the stress run may insert a footnote in a
        # listed paragraph, and its citation lands inside the text.
        norm = lambda x: " ".join(re.sub(r"\d", "", x).split())  # noqa: E731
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
    # Footnotes: one inserted per file with a marker as its text, and the
    # first existing one's text replaced; skriv finds both again on
    # reopening and LibreOffice's text export (which includes note text) has them.
    def lo_has(r, mark):
        pdf = pdfs / (Path(r["file"]).stem + ".pdf")
        if not pdf.exists():
            return False
        text = subprocess.run(["pdftotext", str(pdf), "-"], capture_output=True, text=True).stdout
        return mark in text

    notes_added = [r for r in edited if r.get("note_added")]
    notes_found = [r for r in notes_added if r.get("note_found")]
    notes_lo = [r for r in notes_added if lo_has(r, NOTE_MARK)]
    notes_edited = [r for r in edited if r.get("note_edited")]
    notes_edit_found = [r for r in notes_edited if r.get("note_edit_found")]
    notes_edit_lo = [r for r in notes_edited if lo_has(r, NOTE_EDIT_MARK)]
    # Bold text typed into that note in place, at the caret in its paragraph.
    notes_inplace = [r for r in edited if r.get("note_inplace")]
    notes_inplace_found = [r for r in notes_inplace if r.get("note_inplace_found")]
    notes_inplace_lo = [r for r in notes_inplace if lo_has(r, NOTE_BOLD_MARK)]
    # Pictures: one put into each file, found again by skriv with its bytes and
    # alternative text, and drawn by LibreOffice (an image of 37 by 23 pixels in
    # its PDF: it keeps the pixels of a small picture).
    def lo_shows_picture(r):
        pdf = pdfs / (Path(r["file"]).stem + ".pdf")
        if not pdf.exists():
            return False
        listing = subprocess.run(["pdfimages", "-list", str(pdf)], capture_output=True, text=True).stdout
        for line in listing.splitlines()[2:]:
            cols = line.split()
            if len(cols) > 4 and cols[2] == "image" and cols[3] == "37" and cols[4] == "23":
                return True
        return False

    pics_added = [r for r in edited if r.get("pic_added")]
    pics_found = [r for r in pics_added if r.get("pic_found")]
    pics_lo = [r for r in pics_added if lo_shows_picture(r)]
    pics_missed = [r["file"] for r in pics_added if r not in pics_lo]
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
        f"- **Footnotes inserted with a text: {len(notes_added)}; found again by skriv on"
        f" reopening: {len(notes_found)}; shown by LibreOffice (PDF): {len(notes_lo)}. First existing"
        f" footnote's text replaced in {len(notes_edited)} files; found by skriv:"
        f" {len(notes_edit_found)}; shown by LibreOffice: {len(notes_edit_lo)}**",
        "  (skriv can't find an edited note it doesn't lay out: endnotes in a section.)",
        f"- **Bold text typed into that note in place: {len(notes_inplace)} files; found by skriv"
        f" on reopening (bold too): {len(notes_inplace_found)}; shown by LibreOffice (PDF):"
        f" {len(notes_inplace_lo)}**",
        f"- **Pictures inserted: {len(pics_added)}; found by skriv on reopening (bytes and alt text"
        f" too): {len(pics_found)}; shown by LibreOffice (PDF): {len(pics_lo)}**",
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
        "## Pictures LibreOffice does not show",
        "",
        *[f"- {f}" for f in pics_missed],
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
    print("\n".join(md[:16]))


if __name__ == "__main__":
    main()
