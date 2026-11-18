#!/usr/bin/env python3
# This Source Code Form is subject to the terms of the Mozilla Public
# License, v. 2.0. If a copy of the MPL was not distributed with this
# file, You can obtain one at https://mozilla.org/MPL/2.0/.
#
# Page-count parity: does skriv's own layout (crates/layout, as the app
# runs it) give the same number of pages as LibreOffice for each ODT?
#
# A coarse check, but a cheap one over hundreds of files: a page count that
# differs means a line, paragraph or page broke differently somewhere. It
# also lists what skriv's layout leaves out per file, so differences can be
# read against known gaps (images, frames, tables' borders...).
#
# Usage: python3 -I fidelity/scripts/page_parity.py <dir>... [--out DIR]
# Needs: LibreOffice ($SKRIV_SOFFICE or `soffice`), poppler's `pdfinfo`,
# and the layout fonts (crates/layout/fetch-fonts.sh).

import argparse
import json
import os
import shutil
import subprocess
import sys
import tempfile
from collections import Counter
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]


def skriv_pages(dirs):
    subprocess.run(
        ["cargo", "build", "-q", "--release", "-p", "skriv-layout", "--example", "pages"],
        cwd=ROOT,
        check=True,
    )
    exe = ROOT / "target/release/examples/pages"
    out = subprocess.run([exe, *dirs], cwd=ROOT, check=True, capture_output=True, text=True)
    return {Path(r["file"]).resolve(): r for r in map(json.loads, out.stdout.splitlines())}


def lo_version(soffice):
    out = subprocess.run([soffice, "--version"], capture_output=True, text=True)
    return out.stdout.strip()


def lo_pages(files, soffice, work):
    """Convert to PDF in batches with a private profile; return pages per file."""
    profile = Path(tempfile.mkdtemp(prefix="skriv-lo-profile-"))
    pdfs = work / "pdf"
    pdfs.mkdir(parents=True, exist_ok=True)
    try:
        todo = [f for f in files if not (pdfs / (f.stem + ".pdf")).exists()]
        for i in range(0, len(todo), 40):
            batch = todo[i : i + 40]
            try:
                subprocess.run(
                    [
                        soffice,
                        f"-env:UserInstallation={profile.as_uri()}",
                        "--headless",
                        "--convert-to",
                        "pdf",
                        "--outdir",
                        str(pdfs),
                        *map(str, batch),
                    ],
                    capture_output=True,
                    timeout=60 + 10 * len(batch),
                )
            except subprocess.TimeoutExpired:
                print(f"  LibreOffice timed out on a batch starting at {batch[0].name}", file=sys.stderr)
            print(f"  LibreOffice: {min(i + 40, len(todo))}/{len(todo)}", file=sys.stderr)
    finally:
        shutil.rmtree(profile, ignore_errors=True)
    out = {}
    for f in files:
        pdf = pdfs / (f.stem + ".pdf")
        if not pdf.exists():
            continue
        info = subprocess.run(["pdfinfo", str(pdf)], capture_output=True, text=True).stdout
        for line in info.splitlines():
            if line.startswith("Pages:"):
                out[f] = int(line.split()[1])
    return out


def gaps(omitted):
    """The layout gaps a file hits, as short names."""
    if not omitted:
        return []
    g = [k for k in ("images", "frames", "comments", "footnotes", "table_borders", "columns") if omitted.get(k)]
    if omitted.get("tracked_changes"):
        g.append("tracked_changes")
    g += sorted(omitted.get("other", {}))
    return g


def features(o):
    """What a file uses that the layout draws: page-style switches, headers and footers."""
    f = o.get("features") or {}
    out = []
    if f.get("page_styles"):
        out.append("page_styles")
    if f.get("header_footer"):
        out.append("header_footer")
    return out


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("dirs", nargs="+")
    ap.add_argument("--out", default=str(ROOT / "fidelity/reports/page-parity"))
    args = ap.parse_args()
    soffice = os.environ.get("SKRIV_SOFFICE", "soffice")
    out = Path(args.out)
    out.mkdir(parents=True, exist_ok=True)

    files = sorted(
        {p.resolve() for d in args.dirs for p in Path(d).glob("*.odt")},
        key=lambda p: (p.parent.name, p.name),
    )
    print(f"{len(files)} files", file=sys.stderr)
    ours = skriv_pages(args.dirs)
    theirs = lo_pages(files, soffice, out)

    rows = []
    for f in files:
        o = ours.get(f, {})
        rows.append(
            {
                "file": str(f.relative_to(ROOT)) if f.is_relative_to(ROOT) else str(f),
                "skriv": o.get("pages"),
                "libreoffice": theirs.get(f),
                "error": o.get("error"),
                "ms": o.get("ms"),
                "gaps": gaps(o.get("omitted")),
                "features": features(o),
            }
        )
    both = [r for r in rows if r["skriv"] is not None and r["libreoffice"] is not None]
    same = [r for r in both if r["skriv"] == r["libreoffice"]]
    near = [r for r in both if abs(r["skriv"] - r["libreoffice"]) == 1]
    errors = [r for r in rows if r["error"]]
    no_lo = [r for r in rows if r["libreoffice"] is None]
    clean = [r for r in both if not r["gaps"]]
    clean_same = [r for r in clean if r["skriv"] == r["libreoffice"]]
    gap_count = Counter(g for r in both for g in r["gaps"])
    gap_miss = Counter(g for r in both if r["skriv"] != r["libreoffice"] for g in r["gaps"])
    feat_count = Counter(g for r in both for g in r["features"])
    feat_miss = Counter(g for r in both if r["skriv"] != r["libreoffice"] for g in r["features"])

    version = lo_version(soffice)
    pct = lambda a, b: f"{100 * len(a) / max(1, len(b)):.1f}%"  # noqa: E731
    md = [
        "# Page-count parity: skriv layout vs LibreOffice",
        "",
        f"- LibreOffice: {version}",
        f"- Files: {len(files)}; compared: {len(both)}; skriv could not open: {len(errors)};"
        f" LibreOffice gave no PDF: {len(no_lo)}",
        f"- **Same page count: {len(same)} of {len(both)} ({pct(same, both)})**;"
        f" off by one: {len(near)} ({pct(near, both)})",
        f"- Files skriv lays out completely (no known gap): {len(clean)};"
        f" same page count: {len(clean_same)} ({pct(clean_same, clean)})",
        "",
        "## Known gaps: how often they occur, and among files whose count differs",
        "",
        "| Gap | Files | Of which differ |",
        "|---|---|---|",
        *[f"| {g} | {n} | {gap_miss.get(g, 0)} |" for g, n in gap_count.most_common()],
        "",
        "## Page styles and headers/footers (drawn): how often used, and among files whose count differs",
        "",
        "| Feature | Files | Of which differ |",
        "|---|---|---|",
        *[f"| {g} | {n} | {feat_miss.get(g, 0)} |" for g, n in feat_count.most_common()],
        "",
        "## Differences",
        "",
        "| File | skriv | LibreOffice | Gaps |",
        "|---|---|---|---|",
        *[
            f"| {r['file']} | {r['skriv']} | {r['libreoffice']} | {', '.join(r['gaps'])} |"
            for r in sorted(both, key=lambda r: -abs(r["skriv"] - r["libreoffice"]))
            if r["skriv"] != r["libreoffice"]
        ],
        "",
        "## skriv could not open",
        "",
        *[f"- {r['file']}: {r['error']}" for r in errors],
        "",
    ]
    (out / "summary.md").write_text("\n".join(md))
    (out / "report.json").write_text(json.dumps({"libreoffice": version, "rows": rows}, indent=1))
    print("\n".join(md[:8]))
    print(f"\nWritten to {out}/summary.md")


if __name__ == "__main__":
    main()
