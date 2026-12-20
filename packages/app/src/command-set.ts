// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

// Every command skriv has (see `commands.ts` for what one is) and the menus
// that show some of them. The menus are everyday commands only; the palette
// (Ctrl+/) has all of them.

import { search as searchChars } from './chars'
import {
  type Actions,
  type Choice,
  type Command,
  type CommandDef,
  type Ctx,
  edit,
  type GroupId,
  register,
} from './commands'
import type { Align, LangChoice } from './core-types'
import { choiceOf, PICTURE_STYLES, type PictureAction, PLACEMENTS } from './picbar'
import { pref } from './prefs'
import { LANGUAGE_CHOICES, ticked } from './proofing/language'
import type { ShortcutId } from './shortcuts'

const now = () => performance.now()

const SIZES = [9, 10, 11, 12, 14, 16, 18, 24, 28, 36]
/** Dark enough for 4.5:1 or better on white. */
const COLOURS: [string, string][] = [
  ['Red', '#c9211e'],
  ['Orange', '#a64b00'],
  ['Yellow', '#7a5a00'],
  ['Green', '#1d7a3a'],
  ['Teal', '#0b6e75'],
  ['Blue', '#1f4f7a'],
  ['Purple', '#6b3fa0'],
  ['Grey', '#5a6270'],
]
/** Highlights light enough for black text at 4.5:1 or better. */
const BACKGROUNDS: [string, string][] = [
  ['Yellow', '#fff176'],
  ['Green', '#c5e8b7'],
  ['Blue', '#bfdcf5'],
  ['Pink', '#f8c8dc'],
  ['Grey', '#dde1e6'],
]
/** The families skriv can draw; other fonts in a file show as the nearest of these. */
const FONTS: [string, string][] = [
  ['Liberation Serif', 'Serif · Times-metric'],
  ['Liberation Sans', 'Sans-serif · Arial-metric'],
  ['Carlito', 'Sans-serif · Calibri-metric'],
  ['Caladea', 'Serif · Cambria-metric'],
  ['Liberation Mono', 'Monospace · Courier-metric'],
]
const TABLE_SHADING: [string, string][] = [
  ['None', ''],
  ['Soft Grey', '#f3f4f6'],
  ['Warm Sand', '#f7f5f0'],
  ['Ice Blue', '#eef4fb'],
  ['Sage', '#ecf6ef'],
  ['Amber Tint', '#fef6e4'],
  ['Rose Tint', '#fdf0f2'],
  ['Navy Header', '#1f4f7a'],
]
const TABLE_BORDERS: [string, string][] = [
  ['All borders', 'all'],
  ['Horizontal lines only', 'horizontal'],
  ['Outer frame only', 'outer'],
  ['Minimal (header rule)', 'minimal'],
  ['No borders', 'none'],
]
const parseHexColor = (t: string): string | null => {
  const m = /^#?([0-9a-f]{6})$/i.exec(t.trim())
  return m ? `#${(m[1] as string).toLowerCase()}` : null
}
const LINE_SPACINGS: [string, number][] = [
  ['Single', 100],
  ['1.15', 115],
  ['1.5', 150],
  ['Double', 200],
]
/** Zoom steps in percent, shared with the view's zoom controls. */
export const ZOOMS = [50, 67, 75, 90, 100, 110, 125, 150, 175, 200] as const

const NOT_IN_TABLE = 'The cursor is not in a table'
const NEEDS_PICTURE = 'Select a picture first'
const NO_HERE = 'Nothing can be inserted here'
const HF_ONLY = 'Only in header or footer: page numbers cannot be shown properly in body text'

const canEdit = (ctx: Ctx): true | string => (ctx.ed?.canEditHere() ? true : NO_HERE)
const hasPicture = (ctx: Ctx): true | string => (ctx.ed?.selectedPicture() ? true : NEEDS_PICTURE)
const inNote = (ctx: Ctx) => !!ctx.ed && !!ctx.doc?.noteOf(ctx.ed.head[0])
const inHf = (ctx: Ctx) => !!ctx.ed?.inHeaderFooter()
const inTable = (ctx: Ctx) => !!ctx.ed && !!ctx.doc?.inTable(ctx.ed.head[0])

const state = (ctx: Ctx) => ctx.ed?.state()

const number = (text: string): number | null => {
  const t = text.trim().replace(',', '.')
  return /^\d{1,3}(\.\d)?$/.test(t) ? Number(t) : null
}

const appCmd = (
  id: string,
  da: string,
  en: string,
  group: GroupId,
  action: (app: Actions) => void,
  extra: Partial<Omit<CommandDef, 'id' | 'da' | 'en' | 'group' | 'run'>> = {},
): CommandDef => ({
  id,
  da,
  en,
  group,
  ...extra,
  run: (ctx) => {
    action(ctx.app)
    return null
  },
})

const align = (
  a: Align,
  da: string,
  short: string,
  en: string,
  key: string,
  shortcut: ShortcutId,
): CommandDef => ({
  id: `align-${a}`,
  da,
  en,
  short,
  shortcut,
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

const picCmd = (
  id: string,
  da: string,
  en: string,
  action: PictureAction,
  synonyms: string[],
): CommandDef => ({
  id,
  da,
  en,
  synonyms,
  group: 'insert',
  edits: true,
  enabled: hasPicture,
  run: (ctx) => edit(ctx, (ed) => ed.pictureAction(action)),
})

const noteCmd = (
  id: string,
  da: string,
  en: string,
  endnote: boolean,
  synonyms: string[],
  percent?: string,
): CommandDef => ({
  id,
  da,
  en,
  synonyms,
  group: 'insert',
  ...(percent ? { percent } : {}),
  edits: true,
  enabled: (ctx) => (inNote(ctx) || inHf(ctx) ? 'A note cannot be inserted here' : canEdit(ctx)),
  run: (ctx) => edit(ctx, (ed) => ed.insertNote(endnote, now())),
})

const hfFieldCmd = (
  id: string,
  da: string,
  en: string,
  count: boolean,
  synonyms: string[],
): CommandDef => ({
  id,
  da,
  en,
  synonyms,
  group: 'insert',
  edits: true,
  enabled: (ctx) => (inHf(ctx) ? true : HF_ONLY),
  run: (ctx) => edit(ctx, (ed) => ed.pageField(count, now())),
})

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

function bodyStyle(ctx: Ctx): string | undefined {
  const all = ctx.doc?.styles() ?? []
  return (
    all.find((s) => s.name === 'Text_20_body') ??
    all.find((s) => /^(br[øo]dtekst|text body|body text|normal)$/i.test(s.display))
  )?.name
}

const INTERNAL_STYLE =
  /^(Header|Footer|Header_20_and_20_Footer|Heading|Footnote|Endnote|Index|Index_20_.*|Contents_20_.*|Table_20_Contents|Table_20_Heading|Frame_20_contents)$/
const INTERNAL_DISPLAY =
  /^(sidehoved|sidefod|sidehoved og sidefod|indeks|fodnote|slutnote|overskrift|header|footer|footnote text|endnote text)$/i

function stylePreview(s: { name: string; level: number | null }, body: string): string {
  if (s.level) return `h${Math.min(s.level, 4)}`
  if (s.name === body) return 'body'
  if (s.name === 'Title') return 'title'
  if (s.name === 'Subtitle') return 'subtitle'
  if (s.name === 'Quotations') return 'quote'
  if (s.name === 'Caption') return 'caption'
  return 'plain'
}

export function styleChoices(ctx: Ctx, all = false): Choice[] {
  const styles = ctx.doc?.styles() ?? []
  const current = ctx.ed && ctx.doc?.paraStyle(ctx.ed.head[0])
  const hasBody = bodyStyle(ctx) !== undefined
  const body = bodyStyle(ctx) ?? 'Text_20_body'
  const used = new Set<string>()
  const out: Choice[] = []
  const add = (s: { name: string; display: string; level: number | null }, more = false) => {
    used.add(s.name)
    out.push({
      value: s.name,
      label: s.display,
      on: s.name === current?.name,
      preview: stylePreview(s, body),
      ...(s.level ? { hint: `Level ${s.level}` } : {}),
      ...(more ? { more: true } : {}),
    })
  }
  add(styles.find((s) => s.name === body) ?? { name: body, display: 'Body text', level: null })
  for (const level of [1, 2, 3]) {
    add(
      styles.find((s) => s.level === level) ?? {
        name: `Heading_20_${level}`,
        display: `Heading ${level}`,
        level,
      },
    )
  }
  for (const s of styles) {
    if (used.has(s.name)) continue
    if (
      !all &&
      s.name !== current?.name &&
      (INTERNAL_STYLE.test(s.name) ||
        INTERNAL_DISPLAY.test(s.display) ||
        (s.name === 'Standard' && hasBody))
    )
      continue
    add(s, true)
  }
  return out
}

const COMMANDS: CommandDef[] = [
  // ----------------------------------------------------------------- Filer
  appCmd('new', 'Nyt dokument', 'New document', 'file', (a) => a.newDocument(), {
    synonyms: ['ny', 'nyt', 'tomt dokument', 'blankt', 'new', 'blank', 'create'],
    needsDoc: false,
    hidden: (ctx) => ctx.embed,
  }),
  appCmd('open', 'Åbn…', 'Open…', 'file', (a) => a.open(), {
    synonyms: ['åbn fil', 'open file', 'load', 'dokument'],
    needsDoc: false,
    hidden: (ctx) => ctx.embed,
  }),
  appCmd('save', 'Gem', 'Save', 'file', (a) => a.save(), {
    shortcut: 'save',
    edits: true,
  }),
  appCmd(
    'save-docx',
    'Gem som Word-dokument (.docx)',
    'Save as Word document (.docx)',
    'file',
    (a) => a.saveAs('docx'),
    {
      label: (ctx) =>
        ctx.embed ? 'Download as Word document (.docx)' : 'Save as Word document (.docx)',
      synonyms: ['docx', 'word', 'download', 'hent', 'eksportér', 'export'],
    },
  ),
  appCmd('save-odt', 'Gem som ODT', 'Save as ODT', 'file', (a) => a.saveAs('odt'), {
    label: (ctx) => (ctx.embed ? 'Download as ODT (.odt)' : 'Save as ODT'),
    synonyms: ['odt', 'opendocument', 'libreoffice', 'download', 'hent', 'eksportér', 'export'],
  }),
  appCmd('versions', 'Versionshistorik…', 'Version history…', 'file', (a) => a.versions(), {
    synonyms: ['versioner', 'versions', 'history', 'historik'],
    hidden: (ctx) => !ctx.versions,
  }),
  appCmd('print', 'Udskriv…', 'Print…', 'file', (a) => a.print(false), {
    synonyms: ['printer', 'papir'],
    shortcut: 'print',
  }),
  appCmd('pdf', 'Gem som PDF…', 'Save as PDF…', 'file', (a) => a.exportPdf(), {
    synonyms: ['pdf', 'eksportér', 'export', 'download pdf'],
  }),
  appCmd('keys', 'Tastaturgenveje', 'Keyboard shortcuts', 'file', (a) => a.keys(), {
    synonyms: ['genveje', 'shortcuts', 'hotkeys', 'taster', 'hjælp', 'help'],
    needsDoc: false,
  }),

  // ----------------------------------------------------------------- Edit
  {
    id: 'undo',
    da: 'Fortryd',
    en: 'Undo',
    group: 'edit',
    shortcut: 'undo',
    edits: true,
    enabled: (ctx) => (ctx.ed?.doc.s.can_undo() ? true : 'Nothing to undo'),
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
    enabled: (ctx) => (ctx.ed?.doc.s.can_redo() ? true : 'Nothing to redo'),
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
  appCmd('find', 'Søg…', 'Find…', 'edit', (a) => a.find(false), {
    synonyms: ['søg i dokumentet', 'search'],
    shortcut: 'find',
  }),
  appCmd('replace', 'Søg og erstat…', 'Find and replace…', 'edit', (a) => a.find(true), {
    synonyms: ['erstat', 'replace'],
    shortcut: 'replace',
    edits: true,
  }),

  // ----------------------------------------------------------------- View
  appCmd('zoom-in', 'Zoom ind', 'Zoom in', 'view', (a) => a.zoom('in'), {
    synonyms: ['forstør', 'larger'],
  }),
  appCmd('zoom-out', 'Zoom ud', 'Zoom out', 'view', (a) => a.zoom('out'), {
    synonyms: ['formindsk', 'smaller'],
  }),
  appCmd('zoom-fit', 'Tilpas til bredden', 'Fit to width', 'view', (a) => a.zoom('fit'), {
    synonyms: ['zoom', 'tilpas'],
  }),
  {
    id: 'zoom',
    da: 'Zoom…',
    en: 'Zoom…',
    synonyms: ['zoomniveau', 'procent', 'percent', 'zoom to'],
    group: 'view',
    param: {
      kind: 'choice',
      prompt: 'Choose zoom, or type a percentage',
      choices: () => [
        { value: 'fit', label: 'Fit to width' },
        ...ZOOMS.map((z) => ({ value: `${z}`, label: `${z}%` })),
      ],
      custom: {
        label: (t) => `Zoom ${t}%`,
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
  appCmd(
    'toggle-outline',
    'Vis eller skjul indhold',
    'Show or hide outline',
    'view',
    (a) => a.toggleOutline(),
    {
      synonyms: ['indhold', 'oversigt', 'overskrifter', 'outline', 'navigation'],
      check: { kind: 'check', on: (ctx) => ctx.app.outlineShown },
    },
  ),
  appCmd(
    'toggle-anchors',
    'Vis eller skjul ankre',
    'Show or hide anchors',
    'view',
    (a) => a.toggleAnchors(),
    {
      synonyms: ['ankre', 'anchors', 'billedankre'],
      enabled: (ctx) => (ctx.app.hasAnchors ? true : 'The document has no anchors'),
      check: { kind: 'check', on: (ctx) => ctx.app.anchorsShown },
    },
  ),
  appCmd(
    'toggle-proofing',
    'Stavekontrol til eller fra',
    'Spell check on or off',
    'view',
    (a) => a.toggleProofing(),
    {
      synonyms: ['stavekontrol', 'rettelser', 'proofing', 'spelling', 'grammatik', 'grammar'],
      edits: true,
      check: { kind: 'check', on: (ctx) => ctx.app.proofingOn },
    },
  ),
  appCmd(
    'toggle-invisibles',
    'Vis formateringstegn (¶)',
    'Show formatting marks (¶)',
    'view',
    (a) => a.toggleInvisibles(),
    {
      synonyms: ['pilcrow', 'invisibles', 'whitespace', 'marks', 'formateringstegn', 'usynlige'],
      check: { kind: 'check', on: (ctx) => ctx.app.invisiblesShown },
    },
  ),
  appCmd(
    'toggle-ruler',
    'Vis eller skjul lineal',
    'Show or hide ruler',
    'view',
    (a) => a.toggleRuler(),
    {
      synonyms: ['lineal', 'ruler', 'margins', 'indents', 'tabulatorer', 'tabs'],
      check: { kind: 'check', on: (ctx) => ctx.app.rulerShown },
    },
  ),

  // ----------------------------------------------------------------- Formatér
  toggle('bold', 'Fed', 'Bold', ['fed skrift', 'strong'], 'bold'),
  toggle('italic', 'Kursiv', 'Italic', ['skråskrift', 'emphasis'], 'italic'),
  toggle('underline', 'Understreget', 'Underline', ['understreg'], 'underline'),
  toggle('strike', 'Gennemstreget', 'Strikethrough', ['gennemstreg', 'strike through']),
  toggle('superscript', 'Hævet skrift', 'Superscript', ['hævet', 'exponent'], 'superscript'),
  toggle('subscript', 'Sænket skrift', 'Subscript', ['sænket', 'indeks'], 'subscript'),
  {
    id: 'clear-formatting',
    da: 'Ryd formatering',
    en: 'Clear formatting',
    synonyms: ['ryd', 'nulstil', 'clear', 'reset formatting', 'plain', 'remove formatting'],
    group: 'format',
    shortcut: 'clearFormatting',
    edits: true,
    run: (ctx) => edit(ctx, (ed) => ed.clearFormatting(now())),
  },
  {
    id: 'update-style',
    da: 'Opdater typografi til markering',
    en: 'Update style to match selection',
    synonyms: ['opdater typografi', 'redefine style', 'match selection', 'update heading'],
    group: 'format',
    edits: true,
    run: (ctx) => edit(ctx, (ed) => ed.updateStyleFromSelection(now())),
  },
  {
    id: 'format-painter',
    da: 'Formatpensel',
    en: 'Format painter',
    synonyms: ['pensel', 'kopier format', 'copy format', 'paint format', 'painter'],
    group: 'format',
    shortcut: 'formatPainter',
    edits: true,
    check: { kind: 'check', on: (ctx) => !!ctx.ed?.isFormatPainting() },
    run: (ctx) => {
      ctx.ed?.toggleFormatPainter()
      return null
    },
  },
  {
    id: 'font',
    da: 'Skrifttype',
    en: 'Font',
    synonyms: ['font', 'skrift', 'typografi', 'serif', 'sans'],
    group: 'format',
    edits: true,
    param: {
      kind: 'choice',
      prompt: 'Choose font',
      choices: (ctx) => {
        const s = state(ctx)
        return [
          { value: 'style', label: 'Same as style', on: !!s && !s.direct_font },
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
      prompt: 'Choose size, or type a number',
      choices: (ctx) => {
        const s = state(ctx)
        return [
          ...SIZES.map((n) => ({
            value: `${n}`,
            label: `${n} pt`,
            on: !!s && s.direct_size && !s.mixed_size && s.size === n,
          })),
          { value: 'style', label: 'Same as style', on: !!s && !s.direct_size },
        ]
      },
      custom: {
        label: (t) => `${t.trim()} pt`,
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
    en: 'Color',
    synonyms: [
      'colour',
      'tekstfarve',
      'text color',
      'text colour',
      'rød',
      'blå',
      'grøn',
      'red',
      'blue',
      'green',
    ],
    group: 'format',
    percent: 'color',
    percentAliases: ['colour'],
    edits: true,
    param: {
      kind: 'choice',
      prompt: 'Choose color, or enter a hex value (#1f4f7a)',
      choices: (ctx) => {
        const s = state(ctx)
        const brand = (ctx.brandColors ?? []).map((b) => ({
          value: b.hex,
          label: b.name,
          hint: 'Brand',
          swatch: b.hex,
          on: !!s && s.direct_color && !s.mixed_color && s.color === b.hex,
        }))
        return [
          { value: 'auto', label: 'Automatic', on: !!s && !s.direct_color },
          ...brand,
          ...COLOURS.map(([name, c]) => ({
            value: c,
            label: name,
            swatch: c,
            on: !!s && s.direct_color && !s.mixed_color && s.color === c,
          })),
        ]
      },
      custom: {
        label: (t) => `Custom color (${t.trim()})`,
        parse: parseHexColor,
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
      prompt: 'Choose highlight, or enter a hex value (#fff176)',
      choices: (ctx) => {
        const s = state(ctx)
        return [
          { value: 'none', label: 'None', on: !!s && !s.direct_background && !s.background },
          ...BACKGROUNDS.map(([name, c]) => ({
            value: c,
            label: name,
            swatch: c,
            on: !!s && !s.mixed_background && s.background === c,
          })),
        ]
      },
      custom: {
        label: (t) => `Custom highlight (${t.trim()})`,
        parse: parseHexColor,
      },
    },
    run: (ctx, arg) =>
      arg === undefined
        ? null
        : edit(ctx, (ed) => ed.setValue('background', arg === 'none' ? null : arg, now())),
  },
  align('start', 'Justering: venstre', 'Left', 'Align left', 'left', 'alignLeft'),
  align('center', 'Justering: centreret', 'Center', 'Align center', 'center', 'alignCenter'),
  align('end', 'Justering: højre', 'Right', 'Align right', 'right', 'alignRight'),
  align('justify', 'Justering: lige margener', 'Justify', 'Justify', 'justify', 'justify'),
  {
    id: 'style',
    da: 'Typografi',
    en: 'Paragraph style',
    synonyms: ['afsnitstypografi', 'style', 'styles', 'typografier'],
    group: 'format',
    percent: 'style',
    percentAliases: ['typografi'],
    edits: true,
    param: {
      kind: 'choice',
      prompt: 'Choose style',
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
    percentAliases: ['body', 'normal'],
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
    percentAliases: ['bullets', 'list'],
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
    percentAliases: ['numbers', 'ol'],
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
      prompt: 'Choose line spacing',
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
      return `${pv && pv.before > 0 ? 'Remove' : 'Add'} space before paragraph`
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
      return `${pv && pv.after > 0 ? 'Remove' : 'Add'} space after paragraph`
    },
    synonyms: ['afstand efter', 'fjern afstand efter afsnit', 'space after'],
    group: 'format',
    edits: true,
    run: (ctx) => edit(ctx, (ed) => ed.spaceAround(false, now())),
  },
  appCmd('paragraph', 'Afsnit…', 'Paragraph…', 'format', (a) => a.paragraph(), {
    synonyms: ['afsnitsformat', 'indrykning', 'tabulator', 'tabs', 'indent', 'spacing'],
    edits: true,
  }),
  appCmd('page-setup', 'Sideopsætning…', 'Page setup…', 'format', (a) => a.pageSetup(), {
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
    edits: true,
  }),
  appCmd(
    'apply-master',
    'Anvend virksomhedsmaster',
    'Apply company master',
    'format',
    (a) => a.applyMaster(),
    {
      synonyms: [
        'master',
        'company master',
        'brand',
        'logo',
        'template',
        'virksomhedsmaster',
        'skabelon',
      ],
      edits: true,
      enabled: (ctx) => (ctx.app.hasMaster ? true : 'No company master configured'),
    },
  ),
  appCmd('insert-header', 'Sidehoved', 'Header', 'insert', (a) => a.headerFooter('header'), {
    synonyms: ['sidehoved', 'header', 'top', 'edit header', 'rediger sidehoved'],
    edits: true,
  }),
  appCmd('insert-footer', 'Sidefod', 'Footer', 'insert', (a) => a.headerFooter('footer'), {
    synonyms: ['sidefod', 'footer', 'bottom', 'edit footer', 'rediger sidefod'],
    edits: true,
  }),
  appCmd('page-numbers', 'Sidetal…', 'Page numbers…', 'insert', (a) => a.pageNumbers(), {
    synonyms: [
      'sidetal',
      'sidenummer',
      'sidenumre',
      'sidefod',
      'sidehoved',
      'page number',
      'page numbers',
      'numbering',
      'romertal',
    ],
    percent: 'sidetal',
    percentAliases: ['pagenum', 'pages'],
    edits: true,
  }),
  {
    id: 'language',
    da: 'Sprog',
    en: 'Language',
    synonyms: ['dansk', 'engelsk', 'danish', 'english', 'korrektur', 'proofing language'],
    group: 'format',
    edits: true,
    param: {
      kind: 'choice',
      prompt: 'Choose language',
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
  appCmd(
    'dictionary',
    'Personlig ordbog…',
    'Personal dictionary…',
    'format',
    (a) => a.dictionary(),
    {
      synonyms: ['ordbog', 'dictionary', 'stavekontrol', 'egne ord', 'my words'],
    },
  ),

  // ----------------------------------------------------------------- Table
  {
    ...tableOp('table-insert', 'insert', 'Indsæt tabel', 'Insert table', [
      'tabel',
      'table',
      'gitter',
    ]),
    percent: 'tabel',
    percentAliases: ['table'],
    enabled: canEdit,
    param: {
      kind: 'text',
      prompt: 'Rows and columns, for example 3x4',
      example: '3x4',
      optional: 'Default (3 × 3)',
    },
    run: (ctx, arg) => {
      const size = arg === undefined ? ([3, 3] as [number, number]) : tableSize(arg)
      if (!size) {
        ctx.say('Enter rows and columns, for example 3x4')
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
  {
    id: 'table-header-row',
    da: 'Gentag overskriftsrække',
    en: 'Repeat header row',
    synonyms: ['overskriftsrække', 'header row', 'repeat header', 'tabelhoved'],
    group: 'table',
    edits: true,
    enabled: (ctx) => (inTable(ctx) ? true : NOT_IN_TABLE),
    check: {
      kind: 'check',
      on: (ctx) => !!ctx.ed && (ctx.doc?.tableInfo(ctx.ed.head[0])?.header_rows ?? 0) > 0,
    },
    run: (ctx) => edit(ctx, (ed) => ed.toggleHeaderRow(now())),
  },
  {
    id: 'table-merge-right',
    da: 'Flet med celle til højre',
    en: 'Merge cell right',
    synonyms: ['flet', 'merge', 'colspan', 'sammensæt'],
    group: 'table',
    edits: true,
    enabled: (ctx) => (inTable(ctx) ? true : NOT_IN_TABLE),
    run: (ctx) => edit(ctx, (ed) => ed.mergeCells('right', now())),
  },
  {
    id: 'table-merge-down',
    da: 'Flet med celle under',
    en: 'Merge cell down',
    synonyms: ['flet ned', 'merge down', 'rowspan'],
    group: 'table',
    edits: true,
    enabled: (ctx) => (inTable(ctx) ? true : NOT_IN_TABLE),
    run: (ctx) => edit(ctx, (ed) => ed.mergeCells('down', now())),
  },
  {
    id: 'table-split',
    da: 'Opdel celle',
    en: 'Split cell',
    synonyms: ['split', 'del celle', 'unmerge'],
    group: 'table',
    edits: true,
    enabled: (ctx) => (inTable(ctx) ? true : NOT_IN_TABLE),
    run: (ctx) => edit(ctx, (ed) => ed.splitCell(now())),
  },
  {
    id: 'table-bg',
    da: 'Celleskygge',
    en: 'Cell shading',
    synonyms: ['baggrund', 'shading', 'fill', 'cellefarve', 'table background'],
    group: 'table',
    edits: true,
    enabled: (ctx) => (inTable(ctx) ? true : NOT_IN_TABLE),
    param: {
      kind: 'choice',
      prompt: 'Choose cell shading color',
      choices: () =>
        TABLE_SHADING.map(([label, value]) => ({
          value,
          label,
          ...(value ? { swatch: value } : {}),
        })),
      custom: {
        label: (t) => `Custom shading (${t.trim()})`,
        parse: parseHexColor,
      },
    },
    run: (ctx, arg) =>
      arg === undefined ? null : edit(ctx, (ed) => ed.setCellStyle(arg, null, 'cell', now())),
  },
  {
    id: 'table-border',
    da: 'Tabelrammer',
    en: 'Table borders',
    synonyms: ['rammer', 'kanter', 'borders', 'gridlines'],
    group: 'table',
    edits: true,
    enabled: (ctx) => (inTable(ctx) ? true : NOT_IN_TABLE),
    param: {
      kind: 'choice',
      prompt: 'Choose border style',
      choices: () => TABLE_BORDERS.map(([label, value]) => ({ value, label })),
    },
    run: (ctx, arg) =>
      arg === undefined ? null : edit(ctx, (ed) => ed.setCellStyle(null, arg, 'table', now())),
  },
  {
    id: 'delete-table',
    da: 'Slet tabel',
    en: 'Delete table',
    synonyms: ['fjern tabel', 'remove table'],
    group: 'table',
    edits: true,
    enabled: (ctx) => (inTable(ctx) ? true : NOT_IN_TABLE),
    run: (ctx) => edit(ctx, (ed) => ed.deleteTable(now())),
  },

  // ----------------------------------------------------------------- Insert
  {
    id: 'insert-textbox',
    da: 'Tekstboks',
    en: 'Text box',
    synonyms: ['boks', 'tekstfelt', 'ramme', 'text frame', 'textbox'],
    group: 'insert',
    percent: 'tekstboks',
    percentAliases: ['textbox', 'box'],
    edits: true,
    param: {
      kind: 'text',
      prompt: 'Name of a text box in the document, or blank for a new one',
      optional: 'A new text box',
    },
    run: (ctx, arg) => {
      const ed = ctx.ed
      if (!ed) return null
      ed.lastOutcome = null
      if (arg === undefined || arg === '') {
        ed.insertTextBox(null, {}, now())
        return ed.lastOutcome
      }
      if (!ed.insertBoxToken(arg, now()))
        ctx.say(`There is no text box named "${arg}" in the document`)
      return ed.lastOutcome
    },
  },
  {
    id: 'picture',
    da: 'Billede…',
    en: 'Picture…',
    synonyms: ['figur', 'foto', 'image', 'figure', 'photo', 'indsæt billede', 'insert picture'],
    group: 'insert',
    percent: 'fig',
    percentAliases: ['img', 'image', 'pic'],
    edits: true,
    param: {
      kind: 'text',
      prompt: 'Name of a picture in the document, or blank to choose a file',
      optional: 'Choose an image file…',
    },
    run: (ctx, arg) => {
      if (arg === undefined) {
        ctx.app.pickPicture()
        return null
      }
      const ed = ctx.ed
      if (!ed) return null
      ed.lastOutcome = null
      if (!ed.insertFigure(arg, now()))
        ctx.say(`There is no picture named "${arg}" in the document`)
      return ed.lastOutcome
    },
  },
  {
    id: 'link',
    da: 'Link…',
    en: 'Link…',
    synonyms: ['hyperlink', 'henvisning', 'adresse', 'url', 'web', 'indsæt link', 'insert link'],
    group: 'insert',
    percent: 'link',
    shortcut: 'link',
    edits: true,
    enabled: canEdit,
    param: {
      kind: 'text',
      prompt: 'Address, for example https://frankn.eu',
      example: 'https://',
      optional: 'Open link dialog…',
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
    ...noteCmd(
      'footnote',
      'Fodnote',
      'Footnote',
      false,
      ['note', 'fodnoter', 'footnotes'],
      'fodnote',
    ),
    percentAliases: ['footnote'],
  },
  noteCmd('endnote', 'Slutnote', 'Endnote', true, ['noter', 'endnotes', 'note']),
  {
    id: 'go-note',
    da: 'Gå til noten',
    en: 'Go to note',
    label: (ctx) => (inNote(ctx) ? 'Back to text' : 'Go to note'),
    synonyms: ['tilbage til teksten', 'back to text', 'note', 'fodnote'],
    group: 'insert',
    enabled: (ctx) => (inNote(ctx) || ctx.ed?.citedNote() ? true : 'The cursor is not at a note'),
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
    percentAliases: ['pagebreak', 'pb'],
    shortcut: 'pageBreak',
    edits: true,
    enabled: (ctx) =>
      inNote(ctx) || inHf(ctx) || inTable(ctx)
        ? 'A page break can only be inserted between body paragraphs'
        : true,
    run: (ctx) => edit(ctx, (ed) => ed.pageBreak(now())),
  },
  {
    id: 'line-break',
    da: 'Blødt linjeskift',
    en: 'Soft line break',
    synonyms: ['linjeskift', 'shift enter', 'newline', 'br'],
    group: 'insert',
    percent: 'br',
    edits: true,
    enabled: canEdit,
    run: (ctx) => edit(ctx, (ed) => ed.insertLineBreak(now())),
  },
  {
    id: 'section-landscape',
    da: 'Sektionsskift (liggende)',
    en: 'Landscape section break',
    synonyms: ['liggende side', 'landscape', 'wide page', 'section break'],
    group: 'insert',
    percent: 'landscape',
    percentAliases: ['liggende'],
    edits: true,
    enabled: (ctx) =>
      inNote(ctx) || inHf(ctx) || inTable(ctx)
        ? 'A section break can only be inserted in body text'
        : true,
    run: (ctx) => edit(ctx, (ed) => ed.insertSectionBreak(true, null, now())),
  },
  {
    id: 'section-portrait',
    da: 'Sektionsskift (stående)',
    en: 'Portrait section break',
    synonyms: ['stående side', 'portrait', 'section break'],
    group: 'insert',
    percent: 'portrait',
    percentAliases: ['stående'],
    edits: true,
    enabled: (ctx) =>
      inNote(ctx) || inHf(ctx) || inTable(ctx)
        ? 'A section break can only be inserted in body text'
        : true,
    run: (ctx) => edit(ctx, (ed) => ed.insertSectionBreak(false, null, now())),
  },
  {
    id: 'section-restart',
    da: 'Sektionsskift (start sidetal ved 1)',
    en: 'Section break (restart page numbers)',
    synonyms: ['sektion', 'restart page numbers', 'section break'],
    group: 'insert',
    percent: 'section',
    percentAliases: ['sektion'],
    edits: true,
    enabled: (ctx) =>
      inNote(ctx) || inHf(ctx) || inTable(ctx)
        ? 'A section break can only be inserted in body text'
        : true,
    run: (ctx) => edit(ctx, (ed) => ed.insertSectionBreak(false, 1, now())),
  },
  hfFieldCmd('page-number', 'Sidetal', 'Page number', false, ['sidenummer', 'page numbers']),
  hfFieldCmd('page-count', 'Antal sider', 'Page count', true, [
    'sider i alt',
    'number of pages',
    'total pages',
  ]),
  {
    id: 'toc',
    da: 'Indholdsfortegnelse',
    en: 'Table of contents',
    synonyms: ['toc', 'indhold', 'oversigt', 'contents', 'index', 'indeks'],
    group: 'insert',
    percent: 'toc',
    edits: true,
    enabled: (ctx) =>
      inNote(ctx) || inHf(ctx) ? 'Not available in a note, header, or footer' : canEdit(ctx),
    run: (ctx) => edit(ctx, (ed) => ed.insertToc(now())),
  },
  appCmd(
    'toc-dialog',
    'Indholdsfortegnelse…',
    'Table of contents…',
    'insert',
    (a) => a.tocDialog(true),
    {
      label: (ctx) => (ctx.doc?.hasToc() ? 'Table of contents settings…' : 'Table of contents…'),
      synonyms: ['toc', 'indhold', 'oversigt', 'contents', 'index', 'indeks'],
      edits: true,
      enabled: (ctx) =>
        inNote(ctx) || inHf(ctx) ? 'Not available in a note, header, or footer' : canEdit(ctx),
    },
  ),
  {
    id: 'toc-update',
    da: 'Opdater indholdsfortegnelse',
    en: 'Update table of contents',
    synonyms: ['opdater toc', 'refresh contents', 'update toc', 'index'],
    group: 'insert',
    edits: true,
    enabled: (ctx) => (ctx.doc?.hasToc() ? true : 'The document has no table of contents'),
    run: (ctx) => edit(ctx, (ed) => ed.updateToc(now())),
  },
  {
    id: 'toc-remove',
    da: 'Fjern indholdsfortegnelse',
    en: 'Remove table of contents',
    synonyms: ['slet indholdsfortegnelse', 'remove toc', 'delete toc'],
    group: 'insert',
    edits: true,
    enabled: (ctx) => (ctx.doc?.hasToc() ? true : 'The document has no table of contents'),
    run: (ctx) => edit(ctx, (ed) => ed.removeToc(now())),
  },
  appCmd('date-time', 'Dato og klokkeslæt…', 'Date and time…', 'insert', (a) => a.date(), {
    synonyms: ['dato', 'tid', 'date', 'time', 'klokken', 'felt'],
    edits: true,
    enabled: canEdit,
  }),
  {
    ...dateCommand('date', 'Indsæt dato', 'Insert date', 'dato', 'date', ['i dag', 'today']),
    percentAliases: ['date'],
  },
  {
    ...dateCommand('time', 'Indsæt klokkeslæt', 'Insert time', 'tid', 'time', [
      'klokken',
      'now',
      'nu',
    ]),
    percentAliases: ['time'],
  },
  {
    id: 'chars',
    da: 'Specialtegn…',
    en: 'Special characters…',
    synonyms: ['symbol', 'tegn', 'symbols', 'characters', 'unicode', 'emoji', 'æøå'],
    group: 'insert',
    percent: 'tegn',
    percentAliases: ['char', 'sym'],
    edits: true,
    enabled: canEdit,
    param: {
      kind: 'text',
      prompt: 'Character, or its name (for example euro)',
      example: '§',
      optional: 'Open character picker…',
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
        ctx.say(`No character named "${arg}"`)
        return null
      }
      return edit(ctx, (e) => e.typeText(text, now()))
    },
  },
  appCmd(
    'alt-text',
    'Alternativ tekst…',
    'Alternative text…',
    'insert',
    (a) => a.altEditor(false),
    {
      synonyms: [
        'alt-tekst',
        'alt text',
        'billedbeskrivelse',
        'tilgængelighed',
        'accessibility',
        'beskrivelse',
      ],
      edits: true,
      enabled: hasPicture,
    },
  ),
  appCmd('pic-size', 'Billedstørrelse…', 'Picture size…', 'insert', (a) => a.altEditor(true), {
    synonyms: ['størrelse', 'bredde', 'højde', 'width', 'height', 'resize', 'size'],
    edits: true,
    enabled: hasPicture,
  }),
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
      return look.turned ? 'Set rotation to 0° to crop' : true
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
      return look.cropped ? true : 'The picture is not cropped'
    },
    run: (ctx) => edit(ctx, (ed) => ed.pictureAction('reset-crop')),
  },
  picCmd('rotate-left', 'Rotér 90° til venstre', 'Rotate 90° left', 'rotate-left', [
    'drej',
    'vend',
    'rotate',
    'counterclockwise',
    'mod uret',
  ]),
  picCmd('rotate-right', 'Rotér 90° til højre', 'Rotate 90° right', 'rotate-right', [
    'drej',
    'vend',
    'rotate',
    'clockwise',
    'med uret',
  ]),
  picCmd('rotation', 'Rotation…', 'Rotation…', 'rotation', [
    'vinkel',
    'grader',
    'angle',
    'degrees',
    'rotér billede',
  ]),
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
    enabled: hasPicture,
    param: {
      kind: 'choice',
      prompt: 'Choose placement',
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
    id: 'picture-style',
    da: 'Billedstil',
    en: 'Picture style',
    synonyms: ['skygge', 'shadow', 'rounded', 'border', 'frame', 'ramme', 'afrundet', 'style'],
    group: 'insert',
    edits: true,
    enabled: hasPicture,
    param: {
      kind: 'choice',
      prompt: 'Choose picture style',
      choices: (ctx) => {
        const cur = ctx.ed?.selectedPicture()?.im.st ?? ''
        return PICTURE_STYLES.map((s) => ({
          value: s.id,
          label: s.label,
          hint: s.desc,
          on: cur === s.id,
        }))
      },
    },
    run: (ctx, arg) =>
      arg === undefined ? null : edit(ctx, (ed) => ed.setPictureStyle(arg || null, now())),
  },
  {
    id: 'caption',
    da: 'Billedtekst…',
    en: 'Caption…',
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
    percentAliases: ['caption', 'cap'],
    edits: true,
    enabled: (ctx) => ctx.ed?.captionState() ?? NEEDS_PICTURE,
    run: (ctx) => edit(ctx, (ed) => ed.openCaption()),
  },
  appCmd('ref', 'Henvisning…', 'Cross-reference…', 'insert', (a) => a.reference(), {
    synonyms: ['krydshenvisning', 'reference', 'ref', 'figurhenvisning', 'se figur', 'side'],
    percent: 'ref',
    edits: true,
    enabled: canEdit,
  }),
  {
    id: 'broken-refs',
    da: 'Find brudte henvisninger',
    en: 'Find broken references',
    synonyms: ['brudt', 'henvisning', 'fejl', 'broken', 'reference', 'krydshenvisning'],
    group: 'insert',
    edits: false,
    enabled: (ctx) => (ctx.ed?.brokenReferences().length ? true : 'There are no broken references'),
    param: {
      kind: 'choice',
      prompt: 'Choose a reference',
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
      prompt: kind === 'date' ? 'Choose date format' : 'Choose time format',
      optional: 'Auto-updating field (default)',
      choices: (ctx) =>
        (ctx.doc?.dateFormats() ?? [])
          .filter((f) => f.kind === kind)
          .map((f) => ({ value: f.id, label: f.sample })),
    },
    run: (ctx, arg) => {
      const ed = ctx.ed
      if (!ed) return null
      const formats = ctx.doc?.dateFormats().filter((f) => f.kind === kind) ?? []
      const saved = pref('dateFormat', ctx.scope)
      const f =
        formats.find((x) => x.id === arg) ?? formats.find((x) => x.id === saved) ?? formats[0]
      if (!f) return null
      return edit(ctx, (e) => e.dateTime(f.id, true, now()))
    },
  }
}

for (const c of COMMANDS) register(c)

// ----------------------------------------------------------------- the menus

export type MenuEntry =
  | string
  | { command: string; label: string }
  | { heading: string; id: string; items: string[] }

export type MenuId = 'file' | 'view' | 'format' | 'table' | 'insert'

export interface MenuSpec {
  group: GroupId
  entries: MenuEntry[]
}

export const MENUS: Record<MenuId, MenuSpec> = {
  file: {
    group: 'file',
    entries: ['new', 'open', 'save', 'save-docx', 'save-odt', 'pdf', 'versions', 'print', 'keys'],
  },
  view: {
    group: 'view',
    entries: [
      'toggle-outline',
      'toggle-ruler',
      'toggle-invisibles',
      'toggle-anchors',
      'toggle-proofing',
      'zoom-fit',
      'zoom-in',
      'zoom-out',
    ],
  },
  format: {
    group: 'format',
    entries: [
      {
        heading: 'Font',
        id: 'fmt-style',
        items: [
          'bold',
          'italic',
          'underline',
          'strike',
          'font',
          'size',
          'color',
          'background',
          'format-painter',
          'clear-formatting',
          'update-style',
        ],
      },
      {
        heading: 'Lists',
        id: 'fmt-lists',
        items: ['bullets', 'numbers', 'indent-more', 'indent-less'],
      },
      {
        heading: 'Alignment',
        id: 'fmt-align',
        items: ['align-start', 'align-center', 'align-end', 'align-justify'],
      },
      { heading: 'Paragraph', id: 'fmt-para', items: ['paragraph'] },
      { heading: 'Page', id: 'fmt-page', items: ['page-setup', 'apply-master'] },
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
      'table-header-row',
      'table-merge-right',
      'table-merge-down',
      'table-split',
      'table-bg',
      'table-border',
      'delete-table',
    ],
  },
  insert: {
    group: 'insert',
    entries: [
      'picture',
      'insert-textbox',
      'link',
      { command: 'table-insert', label: 'Table' },
      'footnote',
      'page-break',
      'section-landscape',
      'section-portrait',
      'insert-header',
      'insert-footer',
      'page-numbers',
      'toc-dialog',
      'toc-update',
      'caption',
      'ref',
      'date-time',
      'chars',
    ],
  },
}
