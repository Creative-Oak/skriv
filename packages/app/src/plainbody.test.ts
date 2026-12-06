// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

import { describe, expect, it } from 'vitest'
import { bodyParagraph, plainBody } from './editing'

const style = (name: string | null, display = name ?? '') => ({ name, display })

describe('plainBody: where "- " and "1. " may start a list', () => {
  it('is any body style, however the file names it', () => {
    for (const n of [
      'Standard',
      'Text_20_body',
      'Normal',
      'BodyText2',
      'Body Text 3',
      'Brevtekst',
      'Normal_20__28_Web_29_',
      'Brdtekstkommune',
      'List_20_Paragraph',
      'Listeafsnit',
    ])
      expect(plainBody(style(n), null), n).toBe(true)
    expect(plainBody(null, null)).toBe(true)
    expect(plainBody(style(null), null)).toBe(true)
  })

  it('is not a heading (an outline level), nor a title, caption, quotation, note, header, index or code', () => {
    expect(plainBody(style('Brodtekst1'), 2)).toBe(false)
    for (const n of [
      'Title',
      'Titel',
      'Subtitle',
      'Undertitel',
      'Caption',
      'Billedtekst',
      'Illustration',
      'Figure',
      'Drawing_20_caption',
      'Table_20_caption',
      'Quotations',
      'Citat',
      'Block_20_Quote',
      'Footnote',
      'FootnoteText',
      'Fodnotetekst',
      'Endnote_20_Text',
      'Header',
      'Footer',
      'Sidehoved',
      'Sidefod',
      'Header_20_and_20_Footer',
      'Index',
      'Index_20_1',
      'Indeks',
      'TOC1',
      'Contents_20_1',
      'Indholdsfortegnelse',
      'Preformatted_20_Text',
      'Source_20_Code',
      'List',
      'Heading',
      'Balloon_20_Text',
      'Comment',
      'Kommentar',
      'Annotation',
      'Bibliography',
      'Litteraturliste',
      'Horizontal_20_Line',
      'Marginalia',
    ])
      expect(plainBody(style(n), null), n).toBe(false)
  })

  it('goes by the name the menu shows too', () => {
    expect(plainBody(style('P7', 'Billedtekst'), null)).toBe(false)
    expect(plainBody(style('P7', 'Brevtekst'), null)).toBe(true)
  })
})

describe('bodyParagraph: the style is looked up in the document for its outline level', () => {
  const doc = (name: string, levels: Record<string, number | null>) => ({
    paraStyle: () => ({ name, display: name }),
    styles: () => Object.entries(levels).map(([n, level]) => ({ name: n, level })),
  })

  it('is not a style with an outline level, whatever it is called', () => {
    expect(bodyParagraph(doc('Brodtekst1', { Brodtekst1: 2 }), 0)).toBe(false)
  })

  it('is a style with none, and takes the level of its own style only', () => {
    expect(bodyParagraph(doc('Brodtekst1', { Brodtekst1: null, Other: 1 }), 0)).toBe(true)
    expect(bodyParagraph(doc('Brodtekst1', { Other: 1 }), 0)).toBe(true)
  })
})
