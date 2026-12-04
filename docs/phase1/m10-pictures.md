# Milestone 10: inserting pictures

**Status: works (2026-11-19).** A picture can be put in at the caret
(Indsæt › Billede…, a dropped image file, a pasted image), selected, resized
with the corner handles, deleted and given alternative text. It is stored in
the ODT the way LibreOffice stores one, survives a reload from the browser
copy, and LibreOffice shows it.

## The ODF form, and why

```xml
<draw:frame draw:name="Image1" text:anchor-type="as-char"
            svg:width="5.080cm" svg:height="2.540cm" draw:z-index="0">
  <draw:image xlink:href="Pictures/<32 hex digits>.png" xlink:type="simple"
              xlink:show="embed" xlink:actuate="onLoad"/>
  <svg:desc>Alternative text</svg:desc>
</draw:frame>
```

plus `<manifest:file-entry manifest:full-path="Pictures/…png" manifest:media-type="image/png"/>`
in `META-INF/manifest.xml` and the bytes as the part `Pictures/…`.

| Choice | Why, and the evidence |
|---|---|
| **Anchored as a character (`as-char`)**, in the paragraph at the caret | It is one object position in the paragraph (like a note), it moves with the text, it raises its line, and the layout already places it (the baseline carries it). It is what LibreOffice writes for a picture in a line, and it is the commonest anchor among the frames of LibreOffice's own test files (100 of the 308 `draw:frame`s that name an anchor in the 476 files; `paragraph` 125, `char` 44, `page` 37). **What Insert › Image anchors to in LibreOffice's own dialog could not be measured**: its bundled Python (the UNO bridge) is killed on start by macOS (Gatekeeper's quarantine on the app's Python, exit 137), so no document could be driven from a script. Instead the form was checked against LibreOffice's rendering (below): as-char with no graphic style puts the picture's bottom edge on the line's baseline in LibreOffice's PDF (`pdftotext -bbox`: the text after the picture is at x 239.4 pt for a 5.08 cm picture after "Before " at 56.8 pt, and the line is 72 pt taller), exactly as skriv lays it out. A picture anchored to the paragraph (`t_para` test file) instead overlays the text from the top. |
| **No `draw:style-name`** | LibreOffice's `fr1` style for an as-char picture only sets `vertical-pos="top"`/`vertical-rel="baseline"` (its way of saying "on the baseline") and a few defaults for contrast and colour mode; without it LibreOffice puts the picture on the baseline all the same (same x, same line height in the PDF). Leaving it out keeps the save free of new automatic styles. A re-save by LibreOffice adds the style itself. |
| **`svg:width`/`svg:height` in cm with 3 decimals** | As LibreOffice writes them. The size is the picture's own: pixels at 96 dpi, or the file's stored resolution (PNG `pHYs`, JPEG JFIF density) where it has a sensible one (24 to 2400 dpi), scaled down (aspect kept) to the text width of the paragraph (the page style's body width less the paragraph's indents, or the table cell's width) and to the body's height. |
| **No `loext:mime-type`** | The manifest carries the media type; the attribute needs a namespace a file may not declare. The writer adds `xmlns:draw`, `xmlns:svg` and `xmlns:xlink` to the root of `content.xml` if the file lacked them (a bare file from another producer), and only then. |
| **Alternative text in `svg:desc`** | Measured: LibreOffice's tagged PDF export (`UseTaggedPDF`) puts `svg:title` alone in the figure's `/Alt`, `svg:desc` alone in `/Alt`, and both as "title - desc". LibreOffice's "Alternative text" is the description. skriv writes `svg:desc` (after the `draw:image`, where LibreOffice writes it). For a frame it didn't make, the alternative text it **reads** is, as before, the first `svg:title` or `svg:desc`; setting it replaces that node. An empty text takes both away. |
| **Part name: a hash of the bytes** | `Pictures/<32 hex digits>.<ext>` from two FNV-1a runs over the bytes (LibreOffice's own names are hashes too). Equal bytes are one part: inserting the same picture twice (also after a save) writes it once; two different files that happened to hash alike get a `-1` suffix. |

## What is supported

- **Types:** PNG, JPEG, GIF, WebP and SVG. The type is read from the file's
  first bytes (`skriv_editor::sniff`: kind, size in pixels, resolution), not
  from its name or the browser's idea of its type. Anything else is refused
  with "Filen er ikke et billede, skriv kan indsætte. Brug PNG, JPEG, GIF,
  WebP eller SVG." in the status row, and so is a file over **20 MB**
  ("Billedet er for stort. Billeder må højst fylde 20 MB."). BMP is drawn when a
  file has one but not inserted. SVG is drawn like every picture, through an
  `<img>` from a blob URL (`Doc.imageUrl`), where a script never runs; nothing
  is ever put into the page as markup, and no picture is loaded from anywhere
  but the package. LibreOffice opens an ODT with an SVG part.
- **Where from:** Indsæt › Billede… (a file chooser, several files in one go);
  an image file dropped on the page (at the drop point; the drop overlay says
  "Slip billedet for at sætte det ind"; a non-image file still opens as a
  document); an image on the clipboard (`image/*` files in a paste event win over
  HTML). A selection is replaced.
- **In the core:** `Editor::insert_picture(at, bytes, now)` (one undo step; like a note it is
  derived again for its one paragraph (`rederive`, `EditHint::Para`), not through
  `Editor::sync`, which is for edits that add or remove blocks, and never a full
  derivation),
  `resize_picture(flat, ord, w, h)`, `set_picture_alt(flat, ord, text)`,
  `remove_picture(flat, ord)`; each one undo step. A picture is one `obj`-marked
  object character in its paragraph holding the typed model `Frame` as JSON,
  as a note is; which of a paragraph's pictures is meant is its `ord` (its place
  among the frames holding a `draw:image`; `Img::ord`, `PlacedImage::ord`).
  `PlacedImage` also carries `at`, where it sits in the text. Existing pictures
  (any anchor) can be resized and removed the same way (a resized frame is
  regenerated whole, its `svg:width`/`svg:height` the only attributes changed
  and `style:rel-width`/`rel-height` dropped, which would override them).
- **Bytes:** in the document, so they sync (changed 2026-12-04). A picture put
  in is stored in the Loro map `pictures`, keyed by its part name (the hash
  of the bytes, so an entry is immutable and the same picture put in by two
  peers is one entry), by `LoroFlowDocument::put_picture`. It is committed on
  its own, with the origin `skriv:picture-bytes`, *before* the edit that
  refers to it: an update that carries the frame always has the bytes behind
  it (Loro holds a change until what it depends on has come), and the undo
  manager leaves the commit alone, so undoing a picture never takes bytes
  away that another peer's frame may use. `Editor::image` serves them (the
  document first, then the package); **save writes the ones the document
  still uses** (`Odt::set_added_parts`, manifest entry in LibreOffice's
  one-line form) and leaves out the rest: a picture inserted and undone is not
  written, and one that was written by an earlier save and is undone since is
  taken out of the package and manifest again (`Odt::set_dropped_parts`).
  A part the file itself holds is not copied into the document. Parts the
  file itself had are never dropped. The limit is still 20 MB a picture.
  Bytes are never removed from the map (an undone picture stays in the
  history anyway); a picture is one `u8` array in a snapshot, once however
  often it is used.
- **Local-first:** the pictures are in the Loro state of the snapshot, so a reload
  restores them. The snapshot format is unchanged (`SKS4`); the section `SKS3`
  kept pictures in is written empty, and a `SKS3`/`SKS4` snapshot that has
  pictures there (made before 2026-12-04) has them put into the document when
  it is opened. `SKS1` and `SKS2` snapshots still open. `SEED_FORMAT` did not
  change: the map is written by edits, not by the seed.
- **Untouched elements stay byte-identical:** only the paragraph the picture is in,
  the manifest and (for a file without them) the root's namespace declarations
  change; the edit round trip below counts every other element.

## In the editor

- **Select:** a click on a picture (`as-char` and paragraph-anchored; one fixed to
  the page is not selectable by click, because it may lie behind the text) selects
  it: the selection is exactly its character (an `as-char` picture), so Shift+←
  from right after it selects it too; a frame with four corner handles is drawn in
  the overlay (`pictures.ts`, `.pic-frame`), the caret hidden, and a screen reader
  is told "Billede markeret: …" or "…uden alternativ tekst" (the live region).
- **Resize:** dragging a corner handle scales the picture keeping its aspect
  ratio (the larger of the horizontal and vertical change decides); **Shift** frees
  it. The frame follows the pointer; the core is called once, when the handle is
  let go: one undo step, however long the drag. The corner opposite the one dragged
  stays where it is while dragging. Minimum 8 pt. (The hidden textarea of the
  Firefox/Safari path no longer takes the pointer: it lay over the handle.)
- **Delete:** Delete or Backspace with a picture selected removes it (one undo
  step); Escape leaves it with the caret after it; ← and → move off it like over
  any selection; Enter goes on below it; typing replaces it, as it replaces a
  selected character.
- **Alt text:** after an insertion a panel (`#alt-editor`, as the note's) asks for it
  ("Alternativ tekst": "Beskriv billedet for dem, der ikke kan se det."; Ctrl/Cmd+Enter
  or Gem saves, Esc or Annullér leaves it empty); Indsæt › Alternativ tekst… (off
  unless a picture is selected) reopens it. One undo step each.
- **The semantic layer:** a picture in the text is an `<img alt="…">` in the flow
  (the accessible layer): its alternative text, or, with none, "Billede uden
  alternativ tekst" so it is not passed over as decoration (pictures in headers and
  footers stay decoration, in the aria-hidden paper layer; pictures fixed to the
  page keep an empty alt). The text is set with DOM APIs, never as markup. axe finds
  nothing with a picture selected, with the alt panel open and with the Indsæt menu
  open.

## Tests

- `crates/editor/src/tests/pictures.rs` (16): sniffing each format; layout
  in the line (144 by 72 pt from 192 by 96 px; 144 dpi PNG the same; a 1200 px
  picture fitted to the text width, aspect kept; in a table cell, to the cell);
  save, reopen: bytes, manifest entry, size, other parts untouched, a second
  save identical; the same picture twice stored once (also after a save); undo
  removes it and the save leaves the bytes and manifest entry out; saved, then
  undone, then saved: the part and entry are gone and the manifest is the original's;
  resize changes only `svg:width`/`svg:height` of that frame (the two files differ
  in exactly that text); alt text in `svg:desc`, escaped, undone, emptied; removal;
  refusals (not a picture, over 20 MB: nothing recorded); a snapshot restores the
  picture with its bytes and alt text; existing pictures resized and removed; a
  bare package (no `xlink`, `svg`, `draw` on the root; a manifest with and without
  line breaks); Backspace over the character. `check_derived` runs after every one in
  debug builds, and the random-edit tests (`random_structural_edits_*`) now also
  insert, resize, describe and remove pictures among their edits.
- `packages/app/e2e/pictures.spec.ts` (17 tests, in each of the 3 browser projects):
  insert through a file chooser (size, caret, alt panel); fitted to the text; drop
  (at the point, not opened as a document); paste (the file wins over HTML); refused
  files and the 20 MB limit; undo and redo; click selects (frame, four handles,
  announcement) and a click elsewhere leaves; handle drag keeps aspect and is one
  undo step, from two corners; Shift frees it; Delete and Backspace; arrows,
  Shift+← and Escape; accessible names (with and without alt text); the alt panel
  and its undo (markup in the text stays text); save → ODT with the part, manifest
  entry and `svg:desc`, reopened at the dragged size; reload → "Fortsæt" restores
  the picture and its bytes; axe.
- `crates/editor/examples/stress.rs` and `fidelity/scripts/edit_roundtrip.py`: a
  37 by 23 pixel PNG with alt text is put into the first editable paragraph of
  every file; skriv finds it again on reopening (bytes, type, alt) and LibreOffice's
  PDF must list an image of that size (`pdfimages -list`).

## Numbers

- **Edit round trip** over LibreOffice's own 476 files, with a picture put into each
  (`python3 -I fidelity/scripts/edit_roundtrip.py <corpus>`; LibreOffice 26.8.3.1):
  untouched elements preserved byte for byte **140,912 of 140,912**; **3,102 of 3,102**
  typed insertions found again; 0 panics; bulleted lists 25 of 28; offset maps that
  disagree with the CRDT 0 (all as before the pictures). **Pictures inserted: 261** (the
  first editable paragraph with text in each file that has one; the other files have
  none); **found by skriv on reopening, with bytes, type and alt text: 261**; **shown by
  LibreOffice (an image of the picture's 37 by 23 pixels in its PDF): 254**. The 7 it does
  not show: `extras-odfimport__unreferenced_stream` (LibreOffice can't open this file even
  before the edit); `extras-uiwriter__HiddenSection` (the paragraph is in a hidden
  section); `extras-odfimport__fdo60842` (a cell whose text "should not appear");
  `extras-layout__btlr-cell` and `extras-odfexport__btlr-cell` (a cell with bottom-to-top
  text) and `extras-uiwriter__tdf144317` (a narrow table cell): LibreOffice's PDF has no
  image for a picture in these cells (not investigated further); and `extras-odfexport__tdf152710`, see next.
- **One file LibreOffice stops opening because of a picture:** `tdf152710` is an ODF 1.0
  test file whose `content.xml` and manifest name five pictures that are *not* in its zip.
  LibreOffice opens it with placeholders; once the package has any entry under `Pictures/`
  (bisected: any file there, with or without a manifest entry, a copy of the original with
  one extra `Pictures/x.png` is enough) it fails with "source file could not be loaded".
  skriv doesn't work around a package that names parts it does not have. Without this file
  and the one that never opened, LibreOffice opened 474 of 474 saved files.
- **Formats in LibreOffice** (one picture of each put into the municipal letter by
  `crates/editor/examples/pictures.rs`, converted with LibreOffice to PDF): the PNG,
  JPEG, GIF and WebP (the last LibreOffice-made, lossless, 794 by 1123 px) are in its PDF
  at their pixel size (`pdfimages -list`); the SVG (2 in by 1 in) is drawn, as a vector
  (looked at in `pdftoppm`'s page 1). LibreOffice's tagged PDF has the alt texts
  (`/Alt`: title only, description only, "title - description" with both, measured on
  hand-made frames).
- `cargo test --workspace`: **199 tests** (was 183), all pass; `cargo clippy --workspace
  --all-targets -- -D warnings` and `cargo fmt --all --check` clean; Biome clean; typecheck
  and `pnpm build` clean; app e2e **482 passed, 19 skipped** (was 431 and 19: 17 new tests
  in each of the 3 browser projects). The core is 5,370,039 bytes, 2,137,601 gzipped.

## Not done

- **Moving:** a picture can't be moved by dragging, nor anchored differently (to the
  paragraph, the page) or wrapped by text: insertion is always as a character. Existing
  pictures keep whatever they had. (Resizing from the keyboard is done: Indsæt ›
  Billedstørrelse… opens the alternative-text panel with Bredde and Højde in cm,
  "Bevar forholdet" on by default; Enter saves, as one undo step; a size outside
  0.1–100 cm is refused and said aloud.)
- **Cropping, rotation, captions, borders;** EXIF orientation of a JPEG (a rotated
  photo comes in at the pixel size of its file, and the browser may draw it rotated).
- **Copy and cut of a picture:** the clipboard carries text and blocks; a selected picture
  is deleted by a cut and not copied. Pasting a picture *within* skriv (from the clipboard
  as skriv's own blocks) isn't there. Pictures of another skriv user don't travel through
  sync: the bytes are not in the CRDT (they will need a blob store next to it).
- **Linked pictures** (`xlink:href` to a file) are not drawn, as before; pictures fixed to
  the page are not selected by clicking.
- **A frame LibreOffice wrote with both `svg:title` and `svg:desc`** shows its title as the
  alternative text and an edit replaces the title (the old rule, kept so that nothing
  changes for existing files). LibreOffice's own "Alternative text" is the description.
- **Pictures in headers, footers and notes** can't be selected or inserted.
- **What LibreOffice's Insert › Image does by default** (anchor, wrap, graphic style) is not
  measured, see above; if it turns out to be "to paragraph with optimal wrap", skriv's
  as-char picture is still a valid and common form.
