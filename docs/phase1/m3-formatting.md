# Milestone 3: formatting, styles and lists

**Status: in progress (2026-11-18).** Bold, italic, paragraph styles and
lists (making, removing, levels, Enter and Backspace in them) work, in the
core and in the app, through the typography pill from the UI design; Enter
and Backspace are now fast on long documents. Still to come in milestone 3:
tables, images, more character formatting.

## What works

| | How |
|---|---|
| **Bold and italic** | Ctrl+B / Ctrl+I, or the pill's buttons. Over a selection: on unless all of it has it already. At a caret inside a word: the word. Elsewhere: what you type next. Switching off removes the direct formatting; where the style itself is bold (a heading), it is overridden. |
| **Paragraph styles** | The pill shows the paragraph's style and how much direct formatting it carries ("Brødtekst +1"); its menu lists the document's paragraph styles (headings first, Danish names for LibreOffice's built-in ones) and explains the direct formatting ("Brødtekst med direkte formatering: fed."). Applying a style keeps direct formatting, as LibreOffice does; heading styles make the paragraph a heading at their outline level. |
| **Enter after a heading** | The new paragraph takes the style's next style (body text), without the heading's direct formatting. Splitting a heading in the middle gives two headings. |
| **Lists** | Enter in an item makes a new item (numbering follows); what the item held after the paragraph (a nested list) moves to the new item. Enter in an empty item leaves the list. Backspace at an item's start joins it to the item before, keeping a nested list. |
| **Making and removing lists** | The pill's Punktliste and Nummereret liste buttons (pressed when the caret is in that kind of list): on paragraphs, a new list with a list style of that kind from the document, or a new automatic one (LibreOffice's defaults); on a list of the other kind, the kind switches; on a list of that kind, the items leave it: from the start or the end of the list they move out, from the middle they become list headers (unnumbered, the rest count on), as in LibreOffice. |
| **List levels** | Tab moves an item into a list nested in the item before; Shift+Tab moves it out after that item, and the items after it become its own nested list (as in LibreOffice). A nested list without a style of its own uses the enclosing list's, as ODF says (layout used to number such lists). |
| **Fast Enter and Backspace** | Splitting a paragraph, or joining two neighbours, re-derives just those paragraphs and splices them into the layout input; the paginator takes a `Splice` hint (renumbering what follows, paginating until blocks land where they were). On the 100-page letter: Enter 3.5 ms in the core (was 56–84), a join 3 ms (was 39–46); a key press to the next paint 32–64 ms (was 120–230). The outline and editability checks became linear. |

All of it goes through the CRDT as marks and paragraph properties, one undo
step per change. Every direct property is a `Δ` mark (Western, Asian and
complex-script variants set together, as LibreOffice does); `officeooo:rsid`
bookkeeping doesn't count as formatting.

## Verification

`cargo test -p skriv-editor`: 17 tests, among them bold and italic through
save and reopen, unbolding a bold heading, formatting chosen at the caret,
styles and headings through save and reopen, Enter after a heading, list
Enter and Backspace through save and reopen.

The LibreOffice corpus round trip (`fidelity/scripts/edit_roundtrip.py`,
LibreOffice 26.8.3.1), now also making every insertion bold and pressing
Enter in a list item where the file has one:

| Result | |
|---|---|
| Files edited and saved | 476 of 480 (4 can't be opened: 3 encrypted, 1 not a text document) |
| Edits | 3,113 insertions, all made bold; 471 Enters and joins; 33 new list items |
| **Untouched elements preserved byte for byte** | **146,008 of 146,008** |
| Insertions found on reopening, and bold | **3,113 of 3,113, all bold** |
| **LibreOffice opens the saved file and finds every edit** | **475 of 476** (the one it can't open, it can't open unedited either) |
| **Bulleted lists made by skriv, shown with bullets by LibreOffice** | **26 of 28**; in the other two LibreOffice shows the bullets too, but its text export spells the paragraphs differently (superscript ordinals; tracked changes), so the check can't find them |

Page counts against LibreOffice are unchanged (415 of 475; 9 of 9).

In the browser: a word made bold with Cmd+B (the line re-wraps; the pill
shows "Brødtekst +1"), the paragraph made "Overskrift 2" from the menu (it
becomes an `<h2>` and joins the outline), and both undone.

## Found and fixed

- **Files without automatic styles couldn't take formatting.** 18 files
  have no `office:automatic-styles` element (or an empty one); bold needs a
  new automatic style, and the writer refused. It now adds the element where
  ODF puts it.
- **Text typed next to pretty-printed indentation was frozen into an
  object.** The CRDT keeps text holding a line break as an inline object
  (its line breaks mark paragraphs). The codec made the whole text node one
  object, so text typed beside it merged into the object on export: on
  reopening it could no longer be edited, and formatting landed in the wrong
  place. Now only the white space around a line break is an object
  (`skriv_model::text_pieces`, used by the codec and by layout alike), and
  layout shows it as ODF does (collapsed to one space, none at a paragraph's
  start).

## Not done

- Underline, font, size, colour, alignment: the pill's design has room for
  them; the core's formatting is per ODF property, so each is a small step.
- The style menu shows every paragraph style in the document; LibreOffice's
  long tail of rarely used styles needs a "more" section.
- Enter in a list item, joins across list items, multi-paragraph
  deletes, list changes and undo still re-derive the whole document.
- Lists inside table cells can't be made yet.
