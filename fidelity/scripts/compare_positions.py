#!/usr/bin/env python3
# This Source Code Form is subject to the terms of the Mozilla Public
# License, v. 2.0. If a copy of the MPL was not distributed with this
# file, You can obtain one at https://mozilla.org/MPL/2.0/.
#
# Where does each line of text land: skriv's layout against LibreOffice's PDF?
# For every ODT given, lay it out (crates/layout/examples/dump.rs) and convert
# it with LibreOffice, read the words' positions with `pdftotext -bbox`, and
# match lines by page, first word and x. Prints, per file, the page counts, how
# many lines match, and how far apart (in points) matched lines are
# vertically, after removing the constant offset between a PDF word's bottom
# edge and a baseline. Used for the table and wrapped-picture samples
# (docs/phase1/m3-pages.md), as the notes were checked in m3-notes.md.
#
# Usage: python3 -I fidelity/scripts/compare_positions.py [-v] file.odt...
# Needs: LibreOffice ($SKRIV_SOFFICE or `soffice`), poppler's `pdftotext`, the
# layout fonts (crates/layout/fetch-fonts.sh).

import json
import os
import re
import shutil
import statistics
import subprocess
import sys
import tempfile
from collections import defaultdict
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]


def ours(odt):
    subprocess.run(
        ["cargo", "build", "-q", "--release", "-p", "skriv-layout", "--example", "dump"],
        cwd=ROOT,
        check=True,
    )
    out = subprocess.run(
        [ROOT / "target/release/examples/dump", odt], cwd=ROOT, check=True, capture_output=True, text=True
    ).stdout
    rows = [json.loads(line) for line in out.splitlines()]
    return [r for r in rows if "text" in r], [r for r in rows if "cell" in r], [r for r in rows if "image" in r]


def theirs(odt, work):
    soffice = os.environ.get("SKRIV_SOFFICE", "soffice")
    profile = Path(tempfile.mkdtemp(prefix="skriv-lo-profile-"))
    try:
        subprocess.run(
            [soffice, f"-env:UserInstallation={profile.as_uri()}", "--headless", "--convert-to", "pdf", "--outdir", str(work), str(odt)],
            capture_output=True,
            timeout=120,
        )
    finally:
        shutil.rmtree(profile, ignore_errors=True)
    pdf = work / (Path(odt).stem + ".pdf")
    html = subprocess.run(["pdftotext", "-bbox", str(pdf), "-"], capture_output=True, text=True).stdout
    pages = []
    for chunk in html.split("<page ")[1:]:
        words = []
        for m in re.finditer(r'<word xMin="([\d.]+)" yMin="([\d.]+)" xMax="([\d.]+)" yMax="([\d.]+)">(.*?)</word>', chunk):
            x0, y0, x1, y1 = map(float, m.groups()[:4])
            words.append((x0, y0, x1, y1, m.group(5)))
        pages.append(words)
    # Group words into lines by their bottom edge.
    lines = []
    for pi, words in enumerate(pages):
        by = defaultdict(list)
        for w in words:
            by[round(w[3] * 2) / 2].append(w)
        for y, ws in sorted(by.items()):
            ws.sort()
            # Words far apart are cells side by side, not one line.
            run = [ws[0]]
            for w in ws[1:]:
                if w[0] - run[-1][2] > 14:
                    lines.append({"page": pi, "y": y, "x": run[0][0], "first": " ".join(r[4] for r in run[:3]), "text": " ".join(r[4] for r in run)})
                    run = []
                run.append(w)
            lines.append({"page": pi, "y": y, "x": run[0][0], "first": " ".join(r[4] for r in run[:3]), "text": " ".join(r[4] for r in run)})
    return lines, len(pages)


def unescape(s):
    return s.replace("&amp;", "&").replace("&lt;", "&lt;").replace("&gt;", ">").replace("&quot;", '"').replace("&apos;", "'")


def main():
    args = [a for a in sys.argv[1:] if a != "-v"]
    verbose = "-v" in sys.argv
    work = Path(tempfile.mkdtemp(prefix="skriv-pos-"))
    for odt in args:
        o_lines, o_cells, _ = ours(odt)
        t_lines, t_pages = theirs(odt, work)
        o_pages = 1 + max([r["page"] for r in o_lines] + [0])
        index = defaultdict(list)
        for t in t_lines:
            index[(t["page"], unescape(t["first"]))].append(t)
        pairs, missing = [], []
        for r in o_lines:
            words = r["text"].split()
            if not words:
                continue
            cand = [t for t in index.get((r["page"], unescape(" ".join(words[:3]))), []) if abs(t["x"] - r["x"]) < 4 and not t.get("used")]
            cand.sort(key=lambda t: abs(t["y"] - r["baseline"] - 2.4))
            if cand:
                cand[0]["used"] = True
                pairs.append((r, cand[0]))
            else:
                missing.append(r)
        extra = [t for t in t_lines if not t.get("used")]
        # A PDF word's bottom edge sits a constant distance below its
        # baseline; what can differ by page is LibreOffice keeping the first
        # paragraph's space before at the top of the first page (skriv drops
        # it), so the offset is taken per page.
        by_page = defaultdict(list)
        for r, t in pairs:
            by_page[r["page"]].append(t["y"] - r["baseline"])
        meds = {p: statistics.median(v) for p, v in sorted(by_page.items())}
        resid = [t["y"] - r["baseline"] - meds[r["page"]] for r, t in pairs]
        worst = max((abs(d) for d in resid), default=0.0)
        close = sum(1 for d in resid if abs(d) <= 0.75)
        print(
            f"{Path(odt).name}: pages skriv {o_pages} / LibreOffice {t_pages}; lines skriv {len(o_lines)}, "
            f"LibreOffice {len(t_lines)}; matched {len(pairs)} ({close} within 0.75 pt vertically, "
            f"worst {worst:.2f} pt, offsets per page {', '.join(f'{v:.2f}' for v in meds.values())}); only in skriv {len(missing)}, only in LibreOffice {len(extra)}"
        )
        if verbose:
            for r, t in pairs:
                d = t["y"] - r["baseline"] - meds[r["page"]]
                if abs(d) > 0.75:
                    print(f"  moved {d:+.2f}: p{r['page']} {r['text'][:40]!r}")
            for r in missing:
                print(f"  only skriv: p{r['page']} y={r['y']:.1f} x={r['x']:.1f} {r['text'][:40]!r}")
            for t in extra:
                print(f"  only LO:    p{t['page']} y={t['y']:.1f} x={t['x']:.1f} {t['text'][:40]!r}")
    shutil.rmtree(work, ignore_errors=True)


if __name__ == "__main__":
    main()
