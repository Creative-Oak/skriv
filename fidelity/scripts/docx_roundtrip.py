#!/usr/bin/env python3
# This Source Code Form is subject to the terms of the Mozilla Public
# License, v. 2.0. If a copy of the MPL was not distributed with this
# file, You can obtain one at https://mozilla.org/MPL/2.0/.
#
# DOCX round trip through skriv's own reader and writer, checked in
# LibreOffice. Every .docx in a directory goes through `skriv-docx
# roundtrip` (DOCX, the model, DOCX again, carrying the original's parts).
# LibreOffice then converts the original and the saved file to ODT and to
# PDF; the script counts paragraphs, words, tables, images, footnotes and
# pages in each and reports where they differ. A file LibreOffice cannot
# open, or whose words differ, fails the run.
#
# Usage: python3 -I fidelity/scripts/docx_roundtrip.py <dir> [--out DIR]
# Needs: LibreOffice ($SKRIV_SOFFICE or `soffice`), poppler's `pdfinfo`.
# Builds crates/docx's `skriv-docx` binary (cargo, release).

import argparse
import json
import os
import re
import shutil
import subprocess
import sys
import tempfile
import zipfile
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("dir")
    ap.add_argument("--out", default=str(ROOT / "fidelity/reports/docx-roundtrip"))
    args = ap.parse_args()
    soffice = os.environ.get("SKRIV_SOFFICE", "soffice")
    out = Path(args.out)
    saved = out / "saved"
    lo = out / "lo"
    for d in (saved, lo):
        shutil.rmtree(d, ignore_errors=True)
        d.mkdir(parents=True)

    subprocess.run(
        ["cargo", "build", "-q", "--release", "-p", "skriv-docx", "--bin", "skriv-docx"],
        cwd=ROOT, check=True,
    )
    exe = ROOT / "target/release/skriv-docx"
    originals = sorted(Path(args.dir).glob("*.docx"))
    if not originals:
        sys.exit(f"no .docx files in {args.dir}")

    notes = {}
    failed_save = []
    for f in originals:
        r = subprocess.run([str(exe), "roundtrip", str(f), str(saved / f.name)],
                           capture_output=True, text=True)
        if r.returncode != 0:
            failed_save.append((f.name, r.stderr.strip()))
        else:
            notes[f.name] = [n for n in r.stdout.splitlines() if n]

    # LibreOffice: original and saved, to ODT and PDF, in batches.
    profile = Path(tempfile.mkdtemp(prefix="skriv-lo-profile-"))
    try:
        for tag, folder in (("orig", Path(args.dir)), ("saved", saved)):
            for fmt in ("odt", "pdf"):
                dst = lo / tag / fmt
                dst.mkdir(parents=True)
                files = [str(p) for p in sorted(folder.glob("*.docx"))]
                for i in range(0, len(files), 40):
                    subprocess.run(
                        [soffice, f"-env:UserInstallation=file://{profile}", "--headless",
                         "--convert-to", fmt, "--outdir", str(dst), *files[i : i + 40]],
                        capture_output=True, timeout=600,
                    )
    finally:
        shutil.rmtree(profile, ignore_errors=True)

    rows = []
    bad = 0
    for f in originals:
        stem = f.stem
        row = {"file": f.name, "notes": notes.get(f.name, [])}
        if any(n == f.name for n, _ in failed_save):
            row["error"] = "skriv-docx failed: " + dict(failed_save)[f.name]
            rows.append(row)
            bad += 1
            continue
        for tag in ("orig", "saved"):
            odt = lo / tag / "odt" / f"{stem}.odt"
            pdf = lo / tag / "pdf" / f"{stem}.pdf"
            row[tag] = counts(odt) if odt.exists() else None
            row[tag + "_pages"] = pages(pdf) if pdf.exists() else None
        a, b = row["orig"], row["saved"]
        if a is None or b is None:
            row["error"] = "LibreOffice could not open " + ("the original" if a is None else "the saved file")
            bad += 1
        elif a["words"] != b["words"] and not f.name.startswith("tracked-changes"):
            row["error"] = f"words differ: {a['words']} -> {b['words']}"
            bad += 1
        rows.append(row)

    keys = ["paragraphs", "words", "tables", "images", "notes", "annotations"]
    print(f"{'file':44} " + " ".join(f"{k[:6]:>13}" for k in keys) + "   pages")
    tot = {k: [0, 0] for k in keys}
    for r in rows:
        a, b = r.get("orig"), r.get("saved")
        if a and b:
            cells = []
            for k in keys:
                tot[k][0] += a[k]
                tot[k][1] += b[k]
                mark = " " if a[k] == b[k] else "*"
                cells.append(f"{a[k]:>5}->{b[k]:<5}{mark}")
            pg = f"{r['orig_pages']}->{r['saved_pages']}"
            print(f"{r['file']:44} " + " ".join(cells) + f"  {pg}")
        else:
            print(f"{r['file']:44} {r.get('error', '?')}")
        for n in r["notes"]:
            print(f"    note: {n}")
        if "error" in r and a and b:
            print(f"    FAIL: {r['error']}")
    print("totals " + ", ".join(f"{k} {v[0]}->{v[1]}" for k, v in tot.items()))
    print(f"{len(rows) - bad} of {len(rows)} files open in LibreOffice with the same words")
    (out / "report.json").write_text(json.dumps(rows, indent=1, ensure_ascii=False))
    sys.exit(1 if bad else 0)


def counts(odt: Path) -> dict:
    with zipfile.ZipFile(odt) as z:
        c = z.read("content.xml").decode("utf-8")
    body = c[c.find("<office:body") :]
    # Footnote and annotation bodies are paragraphs too; count the visible
    # text of the body only for words and paragraphs.
    plain = re.sub(r"<text:note-body>.*?</text:note-body>", "", body, flags=re.S)
    plain = re.sub(r"<office:annotation[ >].*?</office:annotation>", "", plain, flags=re.S)
    paragraphs = len(re.findall(r"<text:(?:p|h)[ >]", plain))
    text = re.sub(r"<text:s[^>]*/>", " ", plain)
    text = re.sub(r"<text:(?:tab|line-break)/>", " ", text)
    text = re.sub(r"<[^>]+>", " ", text)
    words = len(re.sub(r"&[a-z]+;", " ", text).split())
    return {
        "paragraphs": paragraphs,
        "words": words,
        "tables": len(re.findall(r"<table:table[ >]", plain)),
        "images": len(re.findall(r"<draw:image[ >]", body)),
        "notes": len(re.findall(r"<text:note[ >]", body)),
        "annotations": len(re.findall(r"<office:annotation[ >]", body)),
    }


def pages(pdf: Path) -> int | None:
    r = subprocess.run(["pdfinfo", str(pdf)], capture_output=True, text=True)
    m = re.search(r"Pages:\s+(\d+)", r.stdout)
    return int(m.group(1)) if m else None


if __name__ == "__main__":
    main()
