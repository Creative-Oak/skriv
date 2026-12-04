# Generated corpus

One LibreOffice-authored document per Spike 1 feature, built through the UNO
API by `fidelity/scripts/uno/skriv_generate.py` (run with
`python3 fidelity/scripts/generate_corpus.py`). Because LibreOffice writes them,
they are real LibreOffice output, not hand-written XML. Regenerating with a
different LibreOffice version changes the bytes; commit the result.

Content is our own. Licence: CC0-1.0.

| File | Exercises |
|---|---|
| `styles-inheritance-and-direct-formatting.odt` | named styles with parents, a character style, bold and margin applied by hand |
| `lists-multilevel-numbering.odt` | three-level numbering from a list style, a bullet list |
| `sections-columns.odt` | a named two-column section |
| `tables-widths-merged.odt` | explicit column widths, merged cells |
| `figures-captions-fields.odt` | embedded image with alt text, caption sequence, bookmark, cross-reference, page number, fixed date |
| `comments-ranged.odt` | a comment on a text range |
| `tracked-changes-pending.odt` | pending insertion, deletion and format change |
| `danish-municipal-letter.odt` | header/footer page fields, address table, footnote, numbered complaint guidance, Danish text |
| `table-of-contents.odt` | a generated table of contents |
| `letterhead-letter-first-page.odt` | a different first-page header with a logo, a running head on later pages, "Side X af Y" in every footer |
| `landscape-page-in-the-middle.odt` | a landscape page style in the middle of portrait pages (set on a table), a page number in each footer |
| `table-rows-split-across-pages.odt` | a repeating header row, a tall row that splits between pages, a row kept whole |
| `wrapped-images-text-beside.odt` | pictures with text on both sides, text to the right of a picture at the left edge, and a picture with no text beside it |
| `picture-with-caption.odt` | a picture with a caption as LibreOffice's "Insert Caption" writes it: an outer frame (anchored to the paragraph) with a text box holding the picture frame and the caption paragraph with a `text:sequence` |
| `picture-with-caption-in-line.odt` | the same, the outer frame anchored as a character |
| `picture-cropped-rotated.odt` | a picture cropped (`fo:clip` on its graphic style) and turned 30 degrees (`draw:transform`, as LibreOffice writes it), text wrapped round it |

These two were added with `generate_corpus.py --only letterhead_letter,landscape_section`, which leaves the other files as they were.

The two caption files were made from a flat ODF written by hand and converted by `soffice --headless --convert-to odt:writer8`, so the package is LibreOffice's.

`picture-cropped-rotated.odt` was made from a flat ODF written by hand and converted by `soffice --headless --convert-to odt:writer8`.

`text-box-and-shapes.odt` was made from a flat ODF written by hand (a text box, a rectangle, an ellipse, a line and a custom shape) and converted by `soffice --headless --convert-to odt:writer8`.
