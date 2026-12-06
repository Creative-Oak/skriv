// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

// Every command skriv has (see `commands.ts` for what one is) and the menus
// that show some of them. The menus are everyday commands only; the palette
// (Ctrl+/) has all of them. Adding a command here is adding an object to
// `COMMANDS`; a menu shows it when its id is in `MENUS`.

import { search as searchChars } from './chars'
import {
  type Choice,
  type Command,
  type CommandDef,
  type Ctx,
  edit,
  type GroupId,
  register,
} from './commands'
import type { Align, LangChoice } from './core'
import { choiceOf, PLACEMENTS } from './picbar'
import { pref } from './prefs'
import { LANGUAGE_CHOICES, ticked } from './proofing/language'

const now = () => performance.now()

export const SIZES = [9, 10, 11, 12, 14, 16, 18, 24, 28, 36]
/** Dark enough for 4.5:1 or better on white. */
export const COLOURS: [string, string][] = [
  ['Rød', '#c9211e'],
  ['Orange', '#a64b00'],
  ['Gul', '#7a5a00'],
  ['Grøn', '#1d7a3a'],
  ['Blågrøn', '#0b6e75'],
  ['Blå', '#1f4f7a'],
  ['Violet', '#6b3fa0'],
  ['Grå', '#5a6270'],
]
/** Highlights light enough for black text at 4.5:1 or better. */
export const BACKGROUNDS: [string, string][] = [
  ['Gul', '#fff176'],
  ['Grøn', '#c5e8b7'],
  ['Blå', '#bfdcf5'],
  ['Lyserød', '#f8c8dc'],
  ['Grå', '#dde1e6'],
]
/** The families skriv can draw; other fonts in a file show as the nearest of these. */
export const FONTS: [string, string][] = [
  ['Liberation Serif', 'Med fødder (serif)'],
  ['Liberation Sans', 'Uden fødder (sans)'],
]
const LINE_SPACINGS: [string, number][] = [
  ['Enkelt', 100],
  ['1,15', 115],
  ['1,5', 150],
  ['Dobbelt', 200],
]
const ZOOMS = [50, 67, 75, 90, 100, 110, 125, 150, 175, 200]

/** Why a command cannot run where it cannot. */
const NOT_IN_TABLE = 'Markøren står ikke i en tabel'
const NEEDS_PICTURE = 'Markér et billede først'
const NO_HERE = 'Her kan der ikke indsættes noget'

const canEdit = (ctx: Ctx): true | string => (ctx.ed?.canEditHere() ? true : NO_HERE)
const inNote = (ctx: Ctx) => !!ctx.ed && !!ctx.doc?.noteOf(ctx.ed.head[0])
const inHf = (ctx: Ctx) => !!ctx.ed?.inHeaderFooter()
const inTable = (ctx: Ctx) => !!ctx.ed && !!ctx.doc?.inTable(ctx.ed.head[0])

const state = (ctx: Ctx) => ctx.ed?.state()

/** A number the person typed: "14", "11,5". */
const number = (text: string): number | null => {
  const t = text.trim().replace(',', '.')
  return /^\d{1,3}(\.\d)?$/.test(t) ? Number(t) : null
}

const align = (a: Align, da: string, short: string, en: string, key: string): CommandDef => ({
  id: `align-${a}`,
  da,
  en,
  short,
  synonyms: [short, key],
  group: 'format',
  edits: true,
  check: { kind: 'radio', on: (ctx) => ctx.ed?.state().align === a },
  run: (ctx) => edit(ctx, (ed) => ed.align(a, now())),
})

const toggle = (
  prop: 'bold' | 'italic' | 'underline' | 'strike' | 'superscript' | 'subscript',
  da: string,
  en: string,
  more: string[] = [],
  shortcut?: Command['shortcut'],
): CommandDef => ({
  id: prop,
  da,
  en,
  synonyms: more,
  group: 'format',
  edits: true,
  ...(shortcut ? { shortcut } : {}),
  check: { kind: 'check', on: (ctx) => !!state(ctx)?.[prop] },
  run: (ctx) => edit(ctx, (ed) => ed.toggle(prop, now())),
})

const tableOp = (
  id: string,
  op: Parameters<NonNullable<Ctx['ed']>['tableEdit']>[0],
  da: string,
  en: string,
  more: string[] = [],
): CommandDef => ({
  id,
  da,
  en,
  synonyms: more,
  group: 'table',
  edits: true,
  ...(op === 'insert'
    ? {}
    : { enabled: (ctx: Ctx): true | string => (inTable(ctx) ? true : NOT_IN_TABLE) }),
  run: (ctx) => edit(ctx, (ed) => ed.tableEdit(op, now())),
})

/** "3x4", "3 × 4", "3 gange 4": rows and columns. */
function tableSize(text: string): [number, number] | null {
  const m = /^\s*(\d{1,3})\s*(?:x|×|\*|gange|by)?\s*(\d{1,3})?\s*$/i.exec(text)
  if (!m) return null
  const rows = Number(m[1])
  return [rows, m[2] ? Number(m[2]) : rows]
}

const heading = (level: number): CommandDef => ({
  id: `heading-${level}`,
  da: `Overskrift ${level}`,
  en: `Heading ${level}`,
  synonyms: [`h${level}`, 'overskrift', 'titel', 'heading'],
  group: 'format',
  ...(level <= 3 ? { percent: `h${level}`, shortcut: `heading${level}` as 'heading1' } : {}),
  edits: true,
  check: {
    kind: 'radio',
    on: (ctx) => {
      const st = ctx.ed && ctx.doc?.paraStyle(ctx.ed.head[0])
      return !!st && ctx.doc?.styles().find((x) => x.name === st.name)?.level === level
    },
  },
  run: (ctx) => edit(ctx, (ed) => ed.heading(level, now())),
})

/** The document's body style: "Brødtekst" (Text body, or what a Word file calls Normal). */
function bodyStyle(ctx: Ctx): string | undefined {
  const all = ctx.doc?.styles() ?? []
  return (
    all.find((s) => s.name === 'Text_20_body') ??
    all.find((s) => /^(br[øo]dtekst|text body|body text|normal)$/i.test(s.display))
  )?.name
}

/** Styles that are the document's own machinery, not something to put on a paragraph. */
const INTERNAL_STYLE =
  /^(Header|Footer|Header_20_and_20_Footer|Heading|Footnote|Endnote|Index|Index_20_.*|Contents_20_.*|Table_20_Contents|Table_20_Heading|Frame_20_contents)$/
const INTERNAL_DISPLAY =
  /^(sidehoved|sidefod|sidehoved og sidefod|indeks|fodnote|slutnote|overskrift|header|footer|footnote text|endnote text)$/i

/** How a style is drawn in the style menu: by its level, or by what it is for. */
function stylePreview(s: { name: string; level: number | null }, body: string): string {
  if (s.level) return `h${Math.min(s.level, 4)}`
  if (s.name === body) return 'body'
  if (s.name === 'Title') return 'title'
  if (s.name === 'Subtitle') return 'subtitle'
  if (s.name === 'Quotations') return 'quote'
  if (s.name === 'Caption') return 'caption'
  return 'plain'
}

/**
 * The paragraph styles the style menu and the palette offer: the body style and
 * Overskrift 1 to 3 first, always (a style the document lacks is made when it
 * is chosen), then the document's other styles that are for people to use.
 * The palette, where a style is looked for by name, takes `all` of them.
 */
export function styleChoices(ctx: Ctx, all = false): Choice[] {
  const styles = ctx.doc?.styles() ?? []
  const now = ctx.ed && ctx.doc?.paraStyle(ctx.ed.head[0])
  const hasBody = bodyStyle(ctx) !== undefined
  const body = bodyStyle(ctx) ?? 'Text_20_body'
  const used = new Set<string>()
  const out: Choice[] = []
  const add = (s: { name: string; display: string; level: number | null }, more = false) => {
    used.add(s.name)
    out.push({
      value: s.name,
      label: s.display,
      on: s.name === now?.name,
      preview: stylePreview(s, body),
      ...(s.level ? { hint: `Niveau ${s.level}` } : {}),
      ...(more ? { more: true } : {}),
    })
  }
  add(styles.find((s) => s.name === body) ?? { name: body, display: 'Brødtekst', level: null })
  for (const level of [1, 2, 3]) {
    add(
      styles.find((s) => s.level === level) ?? {
        name: `Heading_20_${level}`,
        display: `Overskrift ${level}`,
        level,
      },
    )
  }
  for (const s of styles) {
    if (used.has(s.name)) continue
    // The paragraph's own style is shown even when it is one the menu leaves out.
    // "Standard" is the root of the styles, not a second body text: left out
    // where the document has a Brødtekst.
    if (
      !all &&
      s.name !== now?.name &&
      (INTERNAL_STYLE.test(s.name) ||
        INTERNAL_DISPLAY.test(s.display) ||
        (s.name === 'Standard' && hasBody))
    )
      continue
    add(s, true)
  }
  return out
}

export const COMMANDS: CommandDef[] = [
  // ----------------------------------------------------------------- Filer
  // No shortcut: Ctrl/Cmd+N belongs to the browser (a new window), and a page cannot take it.
  {
    id: 'new',
    da: 'Nyt dokument',
    en: 'New document',
    synonyms: ['ny', 'nyt', 'tomt dokument', 'blankt', 'new', 'blank', 'create'],
    group: 'file',
    needsDoc: false,
    hidden: (ctx) => ctx.embed,
    run: (ctx) => {
      ctx.app.newDocument()
      return null
    },
  },
  {
    id: 'open',
    da: 'Åbn…',
    en: 'Open',
    synonyms: ['åbn fil', 'open file', 'load', 'dokument'],
    group: 'file',
    needsDoc: false,
    hidden: (ctx) => ctx.embed,
    run: (ctx) => {
      ctx.app.open()
      return null
    },
  },
  {
    id: 'save',
    da: 'Gem',
    en: 'Save',
    group: 'file',
    shortcut: 'save',
    edits: true,
    run: (ctx) => {
      ctx.app.save()
      return null
    },
  },
  {
    id: 'save-docx',
    da: 'Gem som Word-dokument (.docx)',
    en: 'Save as Word document',
    label: (ctx) =>
      ctx.embed ? 'Hent som Word-dokument (.docx)' : 'Gem som Word-dokument (.docx)',
    synonyms: ['docx', 'word', 'download', 'hent', 'eksportér', 'export'],
    group: 'file',
    run: (ctx) => {
      ctx.app.saveAs('docx')
      return null
    },
  },
  {
    id: 'save-odt',
    da: 'Gem som ODT',
    en: 'Save as ODT',
    label: (ctx) => (ctx.embed ? 'Hent som ODT (.odt)' : 'Gem som ODT'),
    synonyms: ['odt', 'opendocument', 'libreoffice', 'download', 'hent', 'eksportér', 'export'],
    group: 'file',
    run: (ctx) => {
      ctx.app.saveAs('odt')
      return null
    },
  },
  {
    id: 'versions',
    da: 'Versionshistorik…',
    en: 'Version history',
    synonyms: ['versioner', 'versions', 'history', 'historik'],
    group: 'file',
    hidden: (ctx) => !ctx.versions,
    run: (ctx) => {
      ctx.app.versions()
      return null
    },
  },
  {
    id: 'print',
    da: 'Udskriv…',
    en: 'Print',
    synonyms: ['printer', 'papir'],
    group: 'file',
    shortcut: 'print',
    run: (ctx) => {
      ctx.app.print(false)
      return null
    },
  },
  {
    id: 'pdf',
    da: 'Gem som PDF…',
    en: 'Save as PDF',
    synonyms: ['pdf', 'eksportér', 'export'],
    group: 'file',
    run: (ctx) => {
      ctx.app.print(true)
      return null
    },
  },
  {
    id: 'keys',
    da: 'Tastaturgenveje',
    en: 'Keyboard shortcuts',
    synonyms: ['genveje', 'shortcuts', 'hotkeys', 'taster', 'hjælp', 'help'],
    group: 'file',
    needsDoc: false,
    run: (ctx) => {
      ctx.app.keys()
      return null
    },
  },

  // ----------------------------------------------------------------- Redigér
  {
    id: 'undo',
    da: 'Fortryd',
    en: 'Undo',
    group: 'edit',
    shortcut: 'undo',
    edits: true,
    enabled: (ctx) => (ctx.ed?.doc.s.can_undo() ? true : 'Intet at fortryde'),
    run: (ctx) => edit(ctx, (ed) => ed.undo()),
  },
  {
    id: 'redo',
    da: 'Gentag',
    en: 'Redo',
    synonyms: ['gendan', 'repeat'],
    group: 'edit',
    shortcut: 'redo',
    edits: true,
    enabled: (ctx) => (ctx.ed?.doc.s.can_redo() ? true : 'Intet at gentage'),
    run: (ctx) => edit(ctx, (ed) => ed.redo()),
  },
  {
    id: 'select-all',
    da: 'Markér alt',
    en: 'Select all',
    group: 'edit',
    shortcut: 'selectAll',
    run: (ctx) => {
      const ed = ctx.ed
      if (!ed) return null
      const first = ed.firstShown()
      const last = ed.lastShown()
      ed.select([first, 0], [last, ed.doc.length(last)], false, false)
      return null
    },
  },
  {
    id: 'find',
    da: 'Søg…',
    en: 'Find',
    synonyms: ['søg i dokumentet', 'search'],
    group: 'edit',
    shortcut: 'find',
    run: (ctx) => {
      ctx.app.find(false)
      return null
    },
  },
  {
    id: 'replace',
    da: 'Søg og erstat…',
    en: 'Find and replace',
    synonyms: ['erstat', 'replace'],
    group: 'edit',
    shortcut: 'replace',
    edits: true,
    run: (ctx) => {
      ctx.app.find(true)
      return null
    },
  },

  // ----------------------------------------------------------------- Vis
  {
    id: 'zoom-in',
    da: 'Zoom ind',
    en: 'Zoom in',
    synonyms: ['forstør', 'larger'],
    group: 'view',
    run: (ctx) => {
      ctx.app.zoom('in')
      return null
    },
  },
  {
    id: 'zoom-out',
    da: 'Zoom ud',
    en: 'Zoom out',
    synonyms: ['formindsk', 'smaller'],
    group: 'view',
    run: (ctx) => {
      ctx.app.zoom('out')
      return null
    },
  },
  {
    id: 'zoom-fit',
    da: 'Tilpas til bredden',
    en: 'Fit to width',
    synonyms: ['zoom', 'tilpas'],
    group: 'view',
    run: (ctx) => {
      ctx.app.zoom('fit')
      return null
    },
  },
  {
    id: 'zoom',
    da: 'Zoom…',
    en: 'Zoom to',
    synonyms: ['zoomniveau', 'procent', 'percent'],
    group: 'view',
    param: {
      kind: 'choice',
      prompt: 'Vælg zoom, eller skriv en procent',
      choices: () => [
        { value: 'fit', label: 'Tilpas til bredden' },
        ...ZOOMS.map((z) => ({ value: `${z}`, label: `${z} %` })),
      ],
      custom: {
        label: (t) => `Zoom ${t} %`,
        parse: (t) => {
          const n = Number(t.trim().replace(/\s*%$/, ''))
          return Number.isFinite(n) && n >= 25 && n <= 400 ? `${Math.round(n)}` : null
        },
      },
    },
    run: (ctx, arg) => {
      if (arg === undefined) return null
      ctx.app.zoom(arg === 'fit' ? 'fit' : Number(arg))
      return null
    },
  },
  {
    id: 'toggle-outline',
    da: 'Vis eller skjul indhold',
    en: 'Show or hide the outline',
    synonyms: ['indhold', 'oversigt', 'overskrifter', 'outline', 'navigation'],
    group: 'view',
    check: { kind: 'check', on: (ctx) => ctx.app.outlineShown },
    run: (ctx) => {
      ctx.app.toggleOutline()
      return null
    },
  },
  {
    id: 'toggle-anchors',
    da: 'Vis eller skjul ankre',
    en: 'Show or hide anchors',
    synonyms: ['ankre', 'anchors', 'billedankre'],
    group: 'view',
    // Without anything anchored there is nothing to show: the button is hidden too.
    enabled: (ctx) => (ctx.app.hasAnchors ? true : 'Dokumentet har ingen ankre'),
    check: { kind: 'check', on: (ctx) => ctx.app.anchorsShown },
    run: (ctx) => {
      ctx.app.toggleAnchors()
      return null
    },
  },
  {
    id: 'toggle-proofing',
    da: 'Stavekontrol til eller fra',
    en: 'Spell check on or off',
    synonyms: ['stavekontrol', 'rettelser', 'proofing', 'spelling', 'grammatik', 'grammar'],
    group: 'view',
    edits: true,
    check: { kind: 'check', on: (ctx) => ctx.app.proofingOn },
    run: (ctx) => {
      ctx.app.toggleProofing()
      return null
    },
  },

  // ----------------------------------------------------------------- Formatér
  toggle('bold', 'Fed', 'Bold', ['fed skrift', 'strong'], 'bold'),
  toggle('italic', 'Kursiv', 'Italic', ['skråskrift', 'emphasis'], 'italic'),
  toggle('underline', 'Understreget', 'Underline', ['understreg'], 'underline'),
  toggle('strike', 'Gennemstreget', 'Strikethrough', ['gennemstreg', 'strike through']),
  toggle('superscript', 'Hævet skrift', 'Superscript', ['hævet', 'exponent'], 'superscript'),
  toggle('subscript', 'Sænket skrift', 'Subscript', ['sænket', 'indeks'], 'subscript'),
  {
    id: 'font',
    da: 'Skrifttype',
    en: 'Font',
    synonyms: ['font', 'skrift', 'typografi', 'serif', 'sans'],
    group: 'format',
    edits: true,
    param: {
      kind: 'choice',
      prompt: 'Vælg skrifttype',
      choices: (ctx) => {
        const s = state(ctx)
        return [
          { value: 'style', label: 'Som typografien', on: !!s && !s.direct_font },
          ...FONTS.map(([family, hint]) => ({
            value: family,
            label: family,
            hint,
            on: !!s && s.direct_font && !s.mixed_font && s.font === family,
          })),
        ]
      },
    },
    run: (ctx, arg) =>
      arg === undefined
        ? null
        : edit(ctx, (ed) => ed.setValue('font', arg === 'style' ? null : arg, now())),
  },
  {
    id: 'size',
    da: 'Skriftstørrelse',
    en: 'Font size',
    synonyms: ['størrelse', 'size', 'punkt', 'points', 'pt'],
    group: 'format',
    edits: true,
    param: {
      kind: 'choice',
      prompt: 'Vælg størrelse, eller skriv et tal',
      choices: (ctx) => {
        const s = state(ctx)
        return [
          ...SIZES.map((n) => ({
            value: `${n}`,
            label: `${n} punkt`,
            on: !!s && s.direct_size && !s.mixed_size && s.size === n,
          })),
          { value: 'style', label: 'Som typografien', on: !!s && !s.direct_size },
        ]
      },
      custom: {
        label: (t) => `${t.trim()} punkt`,
        parse: (t) => {
          const n = number(t)
          return n !== null && n >= 1 && n <= 400 ? `${n}` : null
        },
      },
    },
    run: (ctx, arg) =>
      arg === undefined
        ? null
        : edit(ctx, (ed) => ed.setValue('size', arg === 'style' ? null : Number(arg), now())),
  },
  {
    id: 'color',
    da: 'Farve',
    en: 'Colour',
    synonyms: ['color', 'tekstfarve', 'text colour', 'rød', 'blå', 'grøn', 'red', 'blue', 'green'],
    group: 'format',
    edits: true,
    param: {
      kind: 'choice',
      prompt: 'Vælg farve',
      choices: (ctx) => {
        const s = state(ctx)
        return [
          { value: 'auto', label: 'Automatisk', on: !!s && !s.direct_color },
          ...COLOURS.map(([name, c]) => ({
            value: c,
            label: name,
            swatch: c,
            on: !!s && s.direct_color && !s.mixed_color && s.color === c,
          })),
        ]
      },
    },
    run: (ctx, arg) =>
      arg === undefined
        ? null
        : edit(ctx, (ed) => ed.setValue('color', arg === 'auto' ? null : arg, now())),
  },
  {
    id: 'background',
    da: 'Baggrund',
    en: 'Highlight',
    synonyms: [
      'fremhæv',
      'markér med farve',
      'highlight',
      'marker',
      'baggrundsfarve',
      'background',
    ],
    group: 'format',
    edits: true,
    param: {
      kind: 'choice',
      prompt: 'Vælg baggrund',
      choices: (ctx) => {
        const s = state(ctx)
        return [
          { value: 'none', label: 'Ingen', on: !!s && !s.direct_background && !s.background },
          ...BACKGROUNDS.map(([name, c]) => ({
            value: c,
            label: name,
            swatch: c,
            on: !!s && !s.mixed_background && s.background === c,
          })),
        ]
      },
    },
    run: (ctx, arg) =>
      arg === undefined
        ? null
        : edit(ctx, (ed) => ed.setValue('background', arg === 'none' ? null : arg, now())),
  },
  align('start', 'Justering: venstre', 'Venstre', 'Align left', 'left'),
  align('center', 'Justering: centreret', 'Centreret', 'Align centre', 'center'),
  align('end', 'Justering: højre', 'Højre', 'Align right', 'right'),
  align('justify', 'Justering: lige margener', 'Lige margener', 'Justify', 'justify'),
  {
    id: 'style',
    da: 'Typografi',
    en: 'Paragraph style',
    synonyms: ['afsnitstypografi', 'style', 'styles', 'typografier'],
    group: 'format',
    edits: true,
    param: {
      kind: 'choice',
      prompt: 'Vælg typografi',
      choices: (ctx) => styleChoices(ctx, true),
    },
    run: (ctx, arg) => (arg === undefined ? null : edit(ctx, (ed) => ed.setStyle(arg, now()))),
  },
  heading(1),
  heading(2),
  heading(3),
  heading(4),
  heading(5),
  heading(6),
  {
    id: 'body-text',
    da: 'Brødtekst',
    en: 'Body text',
    synonyms: ['normal', 'almindelig tekst', 'afsnit', 'paragraph', 'text body'],
    group: 'format',
    percent: 'brødtekst',
    edits: true,
    check: {
      kind: 'radio',
      on: (ctx) => !!ctx.ed && ctx.doc?.paraStyle(ctx.ed.head[0])?.name === bodyStyle(ctx),
    },
    run: (ctx) => {
      const name = bodyStyle(ctx) ?? 'Text_20_body'
      return edit(ctx, (ed) => ed.setStyle(name, now()))
    },
  },
  {
    id: 'bullets',
    da: 'Punktliste',
    en: 'Bulleted list',
    synonyms: ['liste', 'bullets', 'list', 'punkter'],
    group: 'format',
    percent: 'liste',
    shortcut: 'bullets',
    edits: true,
    check: {
      kind: 'check',
      on: (ctx) => !!ctx.ed && ctx.doc?.listKind(ctx.ed.head[0]) === 'bullet',
    },
    run: (ctx) => edit(ctx, (ed) => ed.toggleList(false, now())),
  },
  {
    id: 'numbers',
    da: 'Nummereret liste',
    en: 'Numbered list',
    synonyms: ['liste', 'numbers', 'numbered', 'list', 'nummerering'],
    group: 'format',
    percent: 'nummer',
    shortcut: 'numbers',
    edits: true,
    check: {
      kind: 'check',
      on: (ctx) => !!ctx.ed && ctx.doc?.listKind(ctx.ed.head[0]) === 'number',
    },
    run: (ctx) => edit(ctx, (ed) => ed.toggleList(true, now())),
  },
  {
    id: 'line-spacing',
    da: 'Linjeafstand',
    en: 'Line spacing',
    synonyms: ['linjeafstand', 'spacing', 'enkelt', 'dobbelt', 'single', 'double'],
    group: 'format',
    edits: true,
    param: {
      kind: 'choice',
      prompt: 'Vælg linjeafstand',
      choices: (ctx) => {
        const pv = ctx.ed?.paraValues()
        return LINE_SPACINGS.map(([label, value]) => ({
          value: `${value}`,
          label,
          on: pv?.line_kind === 'percent' && Math.abs(pv.line_value - value) < 0.5,
        }))
      },
    },
    run: (ctx, arg) =>
      arg === undefined
        ? null
        : edit(ctx, (ed) => ed.lineSpacing({ kind: 'percent', value: Number(arg) }, now())),
  },
  {
    id: 'indent-more',
    da: 'Forøg indrykning',
    en: 'Increase indent',
    synonyms: ['indryk', 'indent'],
    group: 'format',
    edits: true,
    run: (ctx) => edit(ctx, (ed) => ed.indentBy(true, now())),
  },
  {
    id: 'indent-less',
    da: 'Formindsk indrykning',
    en: 'Decrease indent',
    synonyms: ['udryk', 'outdent', 'dedent'],
    group: 'format',
    edits: true,
    run: (ctx) => edit(ctx, (ed) => ed.indentBy(false, now())),
  },
  {
    id: 'space-before',
    da: 'Tilføj afstand før afsnit',
    en: 'Add space before paragraph',
    label: (ctx) => {
      const pv = ctx.ed?.paraValues()
      return `${pv && pv.before > 0 ? 'Fjern' : 'Tilføj'} afstand før afsnit`
    },
    synonyms: ['afstand før', 'fjern afstand før afsnit', 'space before'],
    group: 'format',
    edits: true,
    run: (ctx) => edit(ctx, (ed) => ed.spaceAround(true, now())),
  },
  {
    id: 'space-after',
    da: 'Tilføj afstand efter afsnit',
    en: 'Add space after paragraph',
    label: (ctx) => {
      const pv = ctx.ed?.paraValues()
      return `${pv && pv.after > 0 ? 'Fjern' : 'Tilføj'} afstand efter afsnit`
    },
    synonyms: ['afstand efter', 'fjern afstand efter afsnit', 'space after'],
    group: 'format',
    edits: true,
    run: (ctx) => edit(ctx, (ed) => ed.spaceAround(false, now())),
  },
  {
    id: 'paragraph',
    da: 'Afsnit…',
    en: 'Paragraph',
    synonyms: ['afsnitsformat', 'indrykning', 'tabulator', 'tabs', 'indent', 'spacing'],
    group: 'format',
    edits: true,
    run: (ctx) => {
      ctx.app.paragraph()
      return null
    },
  },
  {
    id: 'page-setup',
    da: 'Sideopsætning…',
    en: 'Page setup',
    synonyms: [
      'side',
      'margener',
      'papir',
      'a4',
      'sidehoved',
      'sidefod',
      'margins',
      'header',
      'footer',
      'page',
    ],
    group: 'format',
    edits: true,
    run: (ctx) => {
      ctx.app.pageSetup()
      return null
    },
  },
  {
    id: 'language',
    da: 'Sprog',
    en: 'Language',
    synonyms: ['dansk', 'engelsk', 'danish', 'english', 'korrektur', 'proofing language'],
    group: 'format',
    edits: true,
    param: {
      kind: 'choice',
      prompt: 'Vælg sprog',
      choices: (ctx) => {
        const lang = ctx.ed?.language()
        return LANGUAGE_CHOICES.map(([choice, name]) => ({
          value: choice,
          label: name,
          on: !!lang && ticked(lang, choice),
        }))
      },
    },
    run: (ctx, arg) =>
      arg === undefined ? null : edit(ctx, (ed) => ed.setLanguage(arg as LangChoice, now())),
  },
  {
    id: 'dictionary',
    da: 'Personlig ordbog…',
    en: 'Personal dictionary',
    synonyms: ['ordbog', 'dictionary', 'stavekontrol', 'egne ord', 'my words'],
    group: 'format',
    run: (ctx) => {
      ctx.app.dictionary()
      return null
    },
  },

  // ----------------------------------------------------------------- Tabel
  {
    ...tableOp('table-insert', 'insert', 'Indsæt tabel', 'Insert table', [
      'tabel',
      'table',
      'gitter',
    ]),
    percent: 'tabel',
    enabled: canEdit,
    param: {
      kind: 'text',
      prompt: 'Rækker og kolonner, for eksempel 3x4',
      example: '3x4',
      optional: 'Standard (3 × 3)',
    },
    run: (ctx, arg) => {
      const size = arg === undefined ? ([3, 3] as [number, number]) : tableSize(arg)
      if (!size) {
        ctx.say('Skriv rækker og kolonner, for eksempel 3x4')
        return null
      }
      const [rows, cols] = size
      return edit(ctx, (ed) => ed.insertTable(rows, cols, now()))
    },
  },
  tableOp('row-above', 'row-above', 'Indsæt række over', 'Insert row above'),
  tableOp('row-below', 'row-below', 'Indsæt række under', 'Insert row below'),
  tableOp('delete-row', 'delete-row', 'Slet række', 'Delete row'),
  tableOp('col-left', 'col-left', 'Indsæt kolonne til venstre', 'Insert column left'),
  tableOp('col-right', 'col-right', 'Indsæt kolonne til højre', 'Insert column right'),
  tableOp('delete-col', 'delete-col', 'Slet kolonne', 'Delete column'),

  // ----------------------------------------------------------------- Indsæt
  {
    id: 'insert-textbox',
    da: 'Tekstboks',
    en: 'Text box',
    synonyms: ['boks', 'tekstfelt', 'ramme', 'text frame', 'textbox'],
    group: 'insert',
    percent: 'tekstboks',
    edits: true,
    param: {
      kind: 'text',
      prompt: 'Navnet på en tekstboks i dokumentet, eller tomt for en ny',
      optional: 'En ny tekstboks',
    },
    run: (ctx, arg) => {
      const ed = ctx.ed
      if (!ed) return null
      ed.lastOutcome = null
      if (arg === undefined || arg === '') {
        ed.insertTextBox(null, {}, now())
        return ed.lastOutcome
      }
      // `%tekstboks{label}`: the clipboard's token brings a box of this document back.
      if (!ed.insertBoxToken(arg, now()))
        ctx.say(`Der er ingen tekstboks med navnet «${arg}» i dokumentet`)
      return ed.lastOutcome
    },
  },
  {
    id: 'picture',
    da: 'Billede…',
    en: 'Picture',
    synonyms: ['figur', 'foto', 'image', 'figure', 'photo', 'indsæt billede', 'insert picture'],
    group: 'insert',
    percent: 'fig',
    edits: true,
    param: {
      kind: 'text',
      prompt: 'Navnet på et billede i dokumentet, eller tomt for at vælge en fil',
      optional: 'Vælg en billedfil…',
    },
    run: (ctx, arg) => {
      if (arg === undefined) {
        ctx.app.pickPicture()
        return null
      }
      // `%fig{label}`: the clipboard's token and parser bring a picture of this document back.
      const ed = ctx.ed
      if (!ed) return null
      ed.lastOutcome = null
      if (!ed.insertFigure(arg, now()))
        ctx.say(`Der er intet billede med navnet «${arg}» i dokumentet`)
      return ed.lastOutcome
    },
  },
  {
    id: 'link',
    da: 'Link…',
    en: 'Link',
    synonyms: ['hyperlink', 'henvisning', 'adresse', 'url', 'web', 'indsæt link', 'insert link'],
    group: 'insert',
    percent: 'link',
    shortcut: 'link',
    edits: true,
    enabled: canEdit,
    param: {
      kind: 'text',
      prompt: 'Adressen, for eksempel https://birk.dk',
      example: 'https://',
      optional: 'Åbn linkvinduet…',
    },
    run: (ctx, arg) => {
      if (arg === undefined) {
        ctx.app.link()
        return null
      }
      const ed = ctx.ed
      if (!ed) return null
      ed.lastOutcome = null
      ed.linkTo(arg, now())
      return ed.lastOutcome
    },
  },
  {
    id: 'footnote',
    da: 'Fodnote',
    en: 'Footnote',
    synonyms: ['note', 'fodnoter', 'footnotes'],
    group: 'insert',
    percent: 'fodnote',
    edits: true,
    enabled: (ctx) => (inNote(ctx) || inHf(ctx) ? 'En note kan ikke stå her' : canEdit(ctx)),
    run: (ctx) => edit(ctx, (ed) => ed.insertNote(false, now())),
  },
  {
    id: 'endnote',
    da: 'Slutnote',
    en: 'Endnote',
    synonyms: ['noter', 'endnotes', 'note'],
    group: 'insert',
    edits: true,
    enabled: (ctx) => (inNote(ctx) || inHf(ctx) ? 'En note kan ikke stå her' : canEdit(ctx)),
    run: (ctx) => edit(ctx, (ed) => ed.insertNote(true, now())),
  },
  {
    id: 'go-note',
    da: 'Gå til noten',
    en: 'Go to note',
    label: (ctx) => (inNote(ctx) ? 'Tilbage til teksten' : 'Gå til noten'),
    synonyms: ['tilbage til teksten', 'back to text', 'note', 'fodnote'],
    group: 'insert',
    enabled: (ctx) =>
      inNote(ctx) || ctx.ed?.citedNote() ? true : 'Markøren står ikke ved en note',
    run: (ctx) => {
      const ed = ctx.ed
      if (!ed) return null
      const cited = ed.citedNote()
      if (ctx.doc?.noteOf(ed.head[0])) ed.backToCitation()
      else if (cited) ed.goToNote(cited)
      return null
    },
  },
  {
    id: 'page-break',
    da: 'Sideskift',
    en: 'Page break',
    synonyms: ['ny side', 'new page', 'break'],
    group: 'insert',
    percent: 'sideskift',
    shortcut: 'pageBreak',
    edits: true,
    enabled: (ctx) =>
      inNote(ctx) || inHf(ctx) || inTable(ctx)
        ? 'Et sideskift står mellem afsnit i selve teksten'
        : true,
    run: (ctx) => edit(ctx, (ed) => ed.pageBreak(now())),
  },
  {
    id: 'page-number',
    da: 'Sidetal',
    en: 'Page number',
    synonyms: ['sidenummer', 'page numbers'],
    group: 'insert',
    edits: true,
    enabled: (ctx) =>
      inHf(ctx)
        ? true
        : 'Kun i sidehoved eller sidefod: i selve teksten kan sidetallet ikke vises rigtigt',
    run: (ctx) => edit(ctx, (ed) => ed.pageField(false, now())),
  },
  {
    id: 'page-count',
    da: 'Antal sider',
    en: 'Page count',
    synonyms: ['sider i alt', 'number of pages', 'total pages'],
    group: 'insert',
    edits: true,
    enabled: (ctx) =>
      inHf(ctx)
        ? true
        : 'Kun i sidehoved eller sidefod: i selve teksten kan sidetallet ikke vises rigtigt',
    run: (ctx) => edit(ctx, (ed) => ed.pageField(true, now())),
  },
  {
    id: 'toc',
    da: 'Indholdsfortegnelse',
    en: 'Table of contents',
    synonyms: ['toc', 'indhold', 'oversigt', 'contents'],
    group: 'insert',
    percent: 'toc',
    edits: true,
    enabled: (ctx) =>
      inNote(ctx) || inHf(ctx) ? 'Ikke i en note, et sidehoved eller en sidefod' : canEdit(ctx),
    run: (ctx) => edit(ctx, (ed) => ed.insertToc(now())),
  },
  {
    id: 'toc-update',
    da: 'Opdater indholdsfortegnelse',
    en: 'Update table of contents',
    synonyms: ['opdater toc', 'refresh contents', 'update toc'],
    group: 'insert',
    edits: true,
    enabled: (ctx) => (ctx.doc?.hasToc() ? true : 'Dokumentet har ingen indholdsfortegnelse'),
    run: (ctx) => edit(ctx, (ed) => ed.updateToc(now())),
  },
  {
    id: 'date-time',
    da: 'Dato og klokkeslæt…',
    en: 'Date and time',
    synonyms: ['dato', 'tid', 'date', 'time', 'klokken', 'felt'],
    group: 'insert',
    edits: true,
    enabled: canEdit,
    run: (ctx) => {
      ctx.app.date()
      return null
    },
  },
  dateCommand('date', 'Indsæt dato', 'Insert date', 'dato', 'date', ['i dag', 'today']),
  dateCommand('time', 'Indsæt klokkeslæt', 'Insert time', 'tid', 'time', ['klokken', 'now', 'nu']),
  {
    id: 'chars',
    da: 'Specialtegn…',
    en: 'Special characters',
    synonyms: ['symbol', 'tegn', 'symbols', 'characters', 'unicode', 'emoji', 'æøå'],
    group: 'insert',
    percent: 'tegn',
    edits: true,
    enabled: canEdit,
    param: {
      kind: 'text',
      prompt: 'Tegnet, eller dets navn (for eksempel euro)',
      example: '§',
      optional: 'Åbn tegnvinduet…',
    },
    run: (ctx, arg) => {
      if (arg === undefined) {
        ctx.app.chars()
        return null
      }
      const ed = ctx.ed
      if (!ed) return null
      const text = [...arg.trim()].length === 1 ? arg.trim() : searchChars(arg)[0]?.c
      if (!text) {
        ctx.say(`Der er intet tegn, der hedder «${arg}»`)
        return null
      }
      return edit(ctx, (e) => e.typeText(text, now()))
    },
  },
  {
    id: 'alt-text',
    da: 'Alternativ tekst…',
    en: 'Alternative text',
    synonyms: [
      'alt-tekst',
      'alt text',
      'billedbeskrivelse',
      'tilgængelighed',
      'accessibility',
      'beskrivelse',
    ],
    group: 'insert',
    edits: true,
    enabled: (ctx) => (ctx.ed?.selectedPicture() ? true : NEEDS_PICTURE),
    run: (ctx) => {
      ctx.app.altEditor(false)
      return null
    },
  },
  {
    id: 'pic-size',
    da: 'Billedstørrelse…',
    en: 'Picture size',
    synonyms: ['størrelse', 'bredde', 'højde', 'width', 'height', 'resize', 'size'],
    group: 'insert',
    edits: true,
    enabled: (ctx) => (ctx.ed?.selectedPicture() ? true : NEEDS_PICTURE),
    run: (ctx) => {
      ctx.app.altEditor(true)
      return null
    },
  },
  {
    id: 'crop',
    da: 'Beskær',
    en: 'Crop',
    synonyms: ['beskæring', 'trim', 'klip billede', 'crop picture'],
    group: 'insert',
    edits: true,
    enabled: (ctx) => {
      const look = ctx.ed?.pictureLookState()
      if (!look) return NEEDS_PICTURE
      return look.turned ? 'Sæt rotationen til 0° for at beskære' : true
    },
    run: (ctx) => edit(ctx, (ed) => ed.pictureAction('crop')),
  },
  {
    id: 'reset-crop',
    da: 'Nulstil beskæring',
    en: 'Reset crop',
    synonyms: ['fjern beskæring', 'uncrop', 'undo crop'],
    group: 'insert',
    edits: true,
    enabled: (ctx) => {
      const look = ctx.ed?.pictureLookState()
      if (!look) return NEEDS_PICTURE
      return look.cropped ? true : 'Billedet er ikke beskåret'
    },
    run: (ctx) => edit(ctx, (ed) => ed.pictureAction('reset-crop')),
  },
  {
    id: 'rotate-left',
    da: 'Rotér 90° til venstre',
    en: 'Rotate 90° left',
    synonyms: ['drej', 'vend', 'rotate', 'counterclockwise', 'mod uret'],
    group: 'insert',
    edits: true,
    enabled: (ctx) => (ctx.ed?.selectedPicture() ? true : NEEDS_PICTURE),
    run: (ctx) => edit(ctx, (ed) => ed.pictureAction('rotate-left')),
  },
  {
    id: 'rotate-right',
    da: 'Rotér 90° til højre',
    en: 'Rotate 90° right',
    synonyms: ['drej', 'vend', 'rotate', 'clockwise', 'med uret'],
    group: 'insert',
    edits: true,
    enabled: (ctx) => (ctx.ed?.selectedPicture() ? true : NEEDS_PICTURE),
    run: (ctx) => edit(ctx, (ed) => ed.pictureAction('rotate-right')),
  },
  {
    id: 'rotation',
    da: 'Rotation…',
    en: 'Rotation',
    synonyms: ['vinkel', 'grader', 'angle', 'degrees', 'rotér billede'],
    group: 'insert',
    edits: true,
    enabled: (ctx) => (ctx.ed?.selectedPicture() ? true : NEEDS_PICTURE),
    run: (ctx) => edit(ctx, (ed) => ed.pictureAction('rotation')),
  },
  {
    id: 'picture-placement',
    da: 'Billedplacering',
    en: 'Picture placement',
    synonyms: [
      'placering',
      'tekstombrydning',
      'wrap',
      'flydende',
      'float',
      'i tekst',
      'foran tekst',
      'bag tekst',
    ],
    group: 'insert',
    edits: true,
    enabled: (ctx) => (ctx.ed?.selectedPicture() ? true : NEEDS_PICTURE),
    param: {
      kind: 'choice',
      prompt: 'Vælg placering',
      choices: (ctx) => {
        const pic = ctx.ed?.selectedPicture()
        const p = pic && ctx.doc?.picturePlacement(pic.im.p, pic.im.o)
        const at = p ? choiceOf(p) : -1
        return PLACEMENTS.map((c, i): Choice => ({ value: `${i}`, label: c.label, on: i === at }))
      },
    },
    run: (ctx, arg) => {
      const c = arg === undefined ? undefined : PLACEMENTS[Number(arg)]
      return c ? edit(ctx, (ed) => ed.placePicture(c, now())) : null
    },
  },
  {
    id: 'caption',
    da: 'Billedtekst…',
    en: 'Caption',
    synonyms: [
      'figurtekst',
      'tabeltekst',
      'caption',
      'figur',
      'tabel',
      'nummereret',
      'billedtekst',
    ],
    group: 'insert',
    percent: 'billedtekst',
    edits: true,
    enabled: (ctx) => ctx.ed?.captionState() ?? NEEDS_PICTURE,
    run: (ctx) => edit(ctx, (ed) => ed.openCaption()),
  },
  {
    id: 'ref',
    da: 'Henvisning…',
    en: 'Cross-reference',
    synonyms: ['krydshenvisning', 'reference', 'ref', 'figurhenvisning', 'se figur', 'side'],
    group: 'insert',
    percent: 'ref',
    edits: true,
    enabled: canEdit,
    run: (ctx) => {
      ctx.app.reference()
      return null
    },
  },
  {
    id: 'broken-refs',
    da: 'Find brudte henvisninger',
    en: 'Find broken references',
    synonyms: ['brudt', 'henvisning', 'fejl', 'broken', 'reference', 'krydshenvisning'],
    group: 'insert',
    edits: false,
    enabled: (ctx) =>
      ctx.ed?.brokenReferences().length ? true : 'Der er ingen brudte henvisninger',
    param: {
      kind: 'choice',
      prompt: 'Vælg en henvisning',
      choices: (ctx) =>
        (ctx.ed?.brokenReferences() ?? []).map(
          ([flat, off, text], i): Choice => ({
            value: `${flat}:${off}`,
            label: `${i + 1}. ${text}`,
          }),
        ),
    },
    run: (ctx, arg) => {
      const [f, o] = (arg ?? '').split(':').map(Number)
      if (f !== undefined && o !== undefined && Number.isFinite(f) && Number.isFinite(o))
        ctx.ed?.goToReference(f, o)
      return null
    },
  },
]

/** "Indsæt dato" / "Indsæt klokkeslæt": the first format (or the last one chosen in the dialog), or one named. */
function dateCommand(
  id: string,
  da: string,
  en: string,
  percent: string,
  kind: 'date' | 'time',
  more: string[],
): CommandDef {
  return {
    id,
    da,
    en,
    synonyms: [...more, kind === 'date' ? 'dato' : 'tid'],
    group: 'insert',
    percent,
    edits: true,
    enabled: canEdit,
    param: {
      kind: 'choice',
      prompt: kind === 'date' ? 'Vælg datoformat' : 'Vælg tidsformat',
      optional:
        kind === 'date'
          ? 'Som feltet, der opdateres (standard)'
          : 'Som feltet, der opdateres (standard)',
      choices: (ctx) =>
        (ctx.doc?.dateFormats() ?? [])
          .filter((f) => f.kind === kind)
          .map((f) => ({ value: f.id, label: f.sample })),
    },
    run: (ctx, arg) => {
      const ed = ctx.ed
      if (!ed) return null
      const formats = ctx.doc?.dateFormats().filter((f) => f.kind === kind) ?? []
      let saved: string | null = null
      try {
        saved = pref('dateFormat')
      } catch {
        // No storage: the first format.
      }
      const f =
        formats.find((x) => x.id === arg) ?? formats.find((x) => x.id === saved) ?? formats[0]
      if (!f) return null
      return edit(ctx, (e) => e.dateTime(f.id, true, now()))
    },
  }
}

for (const c of COMMANDS) register(c)

// ----------------------------------------------------------------- the menus

/** One entry of a menu. */
export type MenuEntry =
  | string
  | { command: string; label: string }
  | { heading: string; id: string; items: string[] }

export type MenuId = 'file' | 'format' | 'table' | 'insert'

export interface MenuSpec {
  /** The palette's group "Flere kommandoer…" opens. */
  group: GroupId
  /** The label of the menu (and of its group in the palette). */
  entries: MenuEntry[]
}

/**
 * What the menus show, by command id: everyday commands only. The rest is in
 * the palette, in the menu's group ("Flere kommandoer…" opens it there).
 */
export const MENUS: Record<MenuId, MenuSpec> = {
  file: {
    group: 'file',
    entries: ['new', 'open', 'save', 'save-docx', 'versions', 'print', 'keys'],
  },
  format: {
    group: 'format',
    entries: [
      {
        heading: 'Skrift',
        id: 'fmt-style',
        // The last four ask for their value in the palette's list (the `›`).
        items: ['bold', 'italic', 'underline', 'strike', 'font', 'size', 'color', 'background'],
      },
      {
        heading: 'Lister',
        id: 'fmt-lists',
        items: ['bullets', 'numbers', 'indent-more', 'indent-less'],
      },
      {
        heading: 'Justering',
        id: 'fmt-align',
        items: ['align-start', 'align-center', 'align-end', 'align-justify'],
      },
      { heading: 'Afsnit', id: 'fmt-para', items: ['paragraph'] },
      { heading: 'Side', id: 'fmt-page', items: ['page-setup'] },
    ],
  },
  table: {
    group: 'table',
    entries: [
      'table-insert',
      'row-above',
      'row-below',
      'delete-row',
      'col-left',
      'col-right',
      'delete-col',
    ],
  },
  insert: {
    group: 'insert',
    entries: [
      'picture',
      'insert-textbox',
      'link',
      { command: 'table-insert', label: 'Tabel' },
      'footnote',
      'page-break',
      'toc',
      'caption',
      'ref',
      'date-time',
      'chars',
    ],
  },
}
