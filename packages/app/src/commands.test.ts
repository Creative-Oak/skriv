// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

// The registry: what is in it, how it is searched (Danish and English,
// æøå), when a command can run, and what a `%` keyword stands for. No DOM.

import { describe, expect, it } from 'vitest'
import { MENUS, styleChoices } from './command-set'
import {
  type Actions,
  type Command,
  type Ctx,
  NO_DOCUMENT,
  READ_ONLY,
  Registry,
  registry,
  resolveArg,
} from './commands'
import type { Editing } from './editing'

/** A context with a document open (as far as the commands' conditions look) or none. */
function ctx(over: Partial<Ctx> = {}, open = true): Ctx {
  const ed = open
    ? ({
        canEditHere: () => true,
        inHeaderFooter: () => false,
        head: [0, 0],
        selectedPicture: () => null,
        pictureLookState: () => null,
        state: () => ({}),
        paraValues: () => null,
        language: () => ({ direct: false, mixed: false, lang: null }),
        citedNote: () => undefined,
        doc: { s: { can_undo: () => true, can_redo: () => false } },
      } as unknown as Editing)
    : null
  const doc = open
    ? ({
        noteOf: () => undefined,
        inTable: () => false,
        hasToc: () => false,
        styles: () => [
          { name: 'Text_20_body', display: 'Brødtekst', level: null },
          { name: 'Heading_20_1', display: 'Overskrift 1', level: 1 },
        ],
        paraStyle: () => ({ name: 'Text_20_body', display: 'Brødtekst' }),
        dateFormats: () => [],
      } as unknown as Ctx['doc'])
    : null
  return {
    ed,
    doc,
    readOnly: false,
    embed: false,
    versions: false,
    app: {} as Actions,
    say: () => undefined,
    ...over,
  }
}

const ids = (cs: Command[]) => cs.map((c) => c.id)

describe('the registry', () => {
  it('has every command once, with both names and a group', () => {
    const all = registry.all()
    expect(new Set(ids(all)).size).toBe(all.length)
    for (const c of all) {
      expect(c.da, c.id).toBeTruthy()
      expect(c.en, c.id).toBeTruthy()
      expect(c.group, c.id).toBeTruthy()
    }
  })

  it('has a command for every entry of every menu', () => {
    for (const [name, menu] of Object.entries(MENUS)) {
      const entries = menu.entries.flatMap((e) =>
        typeof e === 'string' ? [e] : 'command' in e ? [e.command] : e.items,
      )
      for (const id of entries) expect(registry.get(id), `${name}: ${id}`).toBeDefined()
    }
  })

  it('has the menus\' own items in the menus\' group, so "Flere kommandoer…" shows them', () => {
    for (const menu of [MENUS.format, MENUS.table, MENUS.insert]) {
      for (const e of menu.entries) {
        // A borrowed item (Tabel in Indsæt) keeps the group of its own menu.
        const list = typeof e === 'string' ? [e] : 'command' in e ? [] : e.items
        for (const id of list) expect(registry.get(id)?.group, id).toBe(menu.group)
      }
    }
  })

  it('keeps the commands that left the menus, in the group of the menu they left', () => {
    const moved: [string, string][] = [
      ['font', 'format'],
      ['size', 'format'],
      ['color', 'format'],
      ['background', 'format'],
      ['superscript', 'format'],
      ['subscript', 'format'],
      ['language', 'format'],
      ['dictionary', 'format'],
      ['endnote', 'insert'],
      ['pic-size', 'insert'],
      ['alt-text', 'insert'],
      ['save-odt', 'file'],
      ['pdf', 'file'],
    ]
    for (const [id, group] of moved) expect(registry.get(id)?.group, id).toBe(group)
  })

  it('lets a new command in with one call, and out again', () => {
    const r = new Registry()
    const off = r.add({
      id: 'crop',
      da: 'Beskær',
      en: 'Crop',
      group: 'insert',
      edits: true,
      run: () => null,
    })
    expect(r.get('crop')?.da).toBe('Beskær')
    expect(ids(r.search('besk', ctx()))).toEqual(['crop'])
    off()
    expect(r.get('crop')).toBeUndefined()
  })
})

describe('search', () => {
  const c = ctx()
  const find = (q: string, group?: Parameters<Registry['search']>[2]) =>
    ids(registry.search(q, c, group))

  it('finds a command by its Danish name', () => {
    expect(find('skriftstørrelse')[0]).toBe('size')
    expect(find('indholdsfortegnelse')[0]).toBe('toc')
  })

  it('finds a command by its English name', () => {
    expect(find('font size')[0]).toBe('size')
    expect(find('table of contents')[0]).toBe('toc')
    expect(find('footnote')[0]).toBe('footnote')
    expect(find('page break')[0]).toBe('page-break')
  })

  it('finds a command by a synonym', () => {
    expect(find('toc')).toContain('toc')
    expect(find('hyperlink')[0]).toBe('link')
    expect(find('docx')).toContain('save-docx')
  })

  it('takes æ, ø and å as typed, and spelled out', () => {
    expect(find('brødtekst')[0]).toBe('body-text')
    expect(find('brodtekst')[0]).toBe('body-text')
    expect(find('broedtekst')[0]).toBe('body-text')
    expect(find('hævet')[0]).toBe('superscript')
    expect(find('haevet')[0]).toBe('superscript')
    expect(find('sænket')[0]).toBe('subscript')
    expect(find('farve')[0]).toBe('color')
    expect(find('søg')).toContain('find')
    expect(find('soeg')).toContain('find')
  })

  it('searches inside one group', () => {
    expect(find('', 'table')).toEqual(ids(registry.all().filter((x) => x.group === 'table')))
    expect(find('række', 'table').length).toBeGreaterThan(0)
    expect(find('række', 'insert')).toEqual([])
    expect(find('billede', 'insert')).toContain('picture')
  })

  it('returns everything, in order, for no query', () => {
    expect(find('')).toEqual(ids(registry.all(c)))
  })

  it('hides what is not offered here', () => {
    expect(find('versionshistorik')).toEqual([])
    expect(ids(registry.search('versionshistorik', ctx({ versions: true })))).toEqual(['versions'])
    expect(find('åbn')).toContain('open')
    expect(ids(registry.search('åbn', ctx({ embed: true })))).not.toContain('open')
  })
})

describe('enabled', () => {
  const get = (id: string) => registry.get(id) as Command

  it('needs a document for most things', () => {
    expect(get('bold').enabled(ctx({}, false))).toBe(NO_DOCUMENT)
    expect(get('keys').enabled(ctx({}, false))).toBe(true)
    expect(get('open').enabled(ctx({}, false))).toBe(true)
  })

  it('refuses what edits in a read-only document, and allows the rest', () => {
    const ro = ctx({ readOnly: true })
    expect(get('bold').enabled(ro)).toBe(READ_ONLY)
    expect(get('size').enabled(ro)).toBe(READ_ONLY)
    expect(get('toc').enabled(ro)).toBe(READ_ONLY)
    expect(get('save').enabled(ro)).toBe(READ_ONLY)
    expect(get('print').enabled(ro)).toBe(true)
    expect(get('find').enabled(ro)).toBe(true)
    expect(get('dictionary').enabled(ro)).toBe(true)
    expect(get('keys').enabled(ro)).toBe(true)
  })

  it('wants the caret in a table for table edits, but not to make one', () => {
    expect(get('delete-row').enabled(ctx())).toBe('Markøren står ikke i en tabel')
    expect(get('table-insert').enabled(ctx())).toBe(true)
    const inTable = ctx()
    ;(inTable.doc as unknown as { inTable: () => boolean }).inTable = () => true
    expect(get('delete-row').enabled(inTable)).toBe(true)
  })

  it('shows and hides anchors only where the document has anything anchored', () => {
    const app = (hasAnchors: boolean) => ({ app: { hasAnchors } as Actions })
    expect(get('toggle-anchors').enabled(ctx(app(false)))).toBe('Dokumentet har ingen ankre')
    expect(get('toggle-anchors').enabled(ctx(app(true)))).toBe(true)
  })

  it('leaves "Standard" out of the style menu where there is a Brødtekst, unless it is the current one', () => {
    const withStandard = (current: string): Ctx => {
      const c = ctx()
      const doc = c.doc as unknown as Record<string, unknown>
      doc.styles = () => [
        { name: 'Standard', display: 'Standard', level: null },
        { name: 'Text_20_body', display: 'Brødtekst', level: null },
        { name: 'Quotations', display: 'Citat', level: null },
      ]
      doc.paraStyle = () => ({ name: current, display: current })
      return c
    }
    const names = (c: Ctx, all = false) => styleChoices(c, all).map((s) => s.label)
    expect(names(withStandard('Text_20_body'))).not.toContain('Standard')
    expect(names(withStandard('Text_20_body'))).toContain('Citat')
    expect(names(withStandard('Standard'))).toContain('Standard')
    expect(names(withStandard('Text_20_body'), true)).toContain('Standard')
  })

  it("wants a selected picture for a picture's alternative text", () => {
    expect(get('alt-text').enabled(ctx())).toBe('Markér et billede først')
  })

  it('has "Henvisning" (%ref) and "Billedtekst" (%billedtekst)', () => {
    expect(get('ref').percent).toBe('ref')
    expect(get('caption').percent).toBe('billedtekst')
    expect(get('broken-refs').da).toBe('Find brudte henvisninger')
  })
})

describe('the % keywords', () => {
  it('are the ones the menu promises', () => {
    const keywords = registry.percent().map((c) => c.percent)
    for (const k of [
      'fig',
      'toc',
      'dato',
      'tid',
      'link',
      'h1',
      'h2',
      'h3',
      'brødtekst',
      'tabel',
      'sideskift',
      'fodnote',
      'tegn',
      'ref',
    ])
      expect(keywords, k).toContain(k)
  })

  it('are lower case, are unique and start with a letter', () => {
    const keywords = registry.percent().map((c) => c.percent as string)
    expect(new Set(keywords).size).toBe(keywords.length)
    for (const k of keywords) expect(k, k).toMatch(/^\p{Ll}[\p{Ll}\p{N}]*$/u)
  })

  it('find their command', () => {
    expect(registry.byPercent('h1')?.id).toBe('heading-1')
    expect(registry.byPercent('BRØDTEKST')?.id).toBe('body-text')
    expect(registry.byPercent('nej')).toBeUndefined()
  })
})

describe('arguments', () => {
  const get = (id: string) => registry.get(id) as Command
  const c = ctx()

  it('take a choice by its value or its label, or a typed number', () => {
    expect(resolveArg(get('size'), c, '14')).toBe('14')
    expect(resolveArg(get('size'), c, '14 punkt')).toBe('14')
    expect(resolveArg(get('size'), c, '13')).toBe('13')
    expect(resolveArg(get('size'), c, '11,5')).toBe('11.5')
    expect(resolveArg(get('size'), c, 'meget')).toBeNull()
    expect(resolveArg(get('size'), c, 'som typografien')).toBe('style')
    expect(resolveArg(get('language'), c, 'engelsk')).toBe('en')
    expect(resolveArg(get('color'), c, 'blå')).toBe('#1f4f7a')
    expect(resolveArg(get('zoom'), c, '150')).toBe('150')
    expect(resolveArg(get('zoom'), c, '9999')).toBeNull()
  })

  it('take free text as it is', () => {
    expect(resolveArg(get('link'), c, ' https://birk.dk ')).toBe('https://birk.dk')
    expect(resolveArg(get('link'), c, '  ')).toBeNull()
  })

  it('are not a thing for a command without a parameter', () => {
    expect(resolveArg(get('toc'), c, 'x')).toBeNull()
  })
})

describe('picture commands', () => {
  const c = ctx()
  it('crop and rotate are registered in the palette group and wait for a picture', () => {
    for (const id of ['crop', 'reset-crop', 'rotate-left', 'rotate-right', 'rotation']) {
      const cmd = registry.get(id)
      expect(cmd, id).toBeDefined()
      expect(cmd?.enabled(c), id).toBe('Markér et billede først')
      expect(cmd?.enabled(ctx({ readOnly: true })), id).toBe(READ_ONLY)
    }
  })

  it('are found by their Danish and English names', () => {
    expect(registry.search('beskær', c)[0]?.id).toBe('crop')
    expect(registry.search('rotate left', c)[0]?.id).toBe('rotate-left')
    expect(registry.search('rotér højre', c)[0]?.id).toBe('rotate-right')
  })

  it('crop is off while the picture is turned, reset only when it is cropped', () => {
    const look = (cropped: boolean, turned: boolean) =>
      ctx({
        ed: {
          ...(c.ed as object),
          selectedPicture: () => ({}),
          pictureLookState: () => ({ cropped, turned }),
        } as unknown as Editing,
      })
    expect(registry.get('crop')?.enabled(look(false, true))).toContain('rotationen til 0°')
    expect(registry.get('crop')?.enabled(look(false, false))).toBe(true)
    expect(registry.get('reset-crop')?.enabled(look(false, false))).toBe(
      'Billedet er ikke beskåret',
    )
    expect(registry.get('reset-crop')?.enabled(look(true, false))).toBe(true)
  })
})
