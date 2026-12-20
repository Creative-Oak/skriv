// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

// skriv in the browser: the editor coordinator, mountable into any element.
// Feature logic lives in focused controllers (`editor-io.ts`, `editor-pill.ts`,
// `editor-outline.ts`, `editor-alt.ts`, `editor-status.ts`). Everything the
// editor puts on the page goes through its `Scope` and per-editor `Geometry`.

import { announcer, keysDialog, regions } from './a11y'
import { captionDialog } from './captiondialog'
import { charDialog } from './chardialog'
import { blocksToHtml, clearLastCopy, htmlToBlocks } from './clipboard'
import type { CollabConfig, CollabHandle, EditorContext, StartCollab } from './collab-api'
import { MENUS } from './command-set'
import { type Actions, type Command, type Ctx, nameOf, registry } from './commands'
import { type Core, type Doc, type Outcome, type Pos, start } from './core'
import type { DocumentMasterConfig, DocumentMasterSpec } from './core-types'
import { isOurTrap } from './crash'
import { dateDialog } from './datedialog'
import { Editing } from './editing'
import { AltPictureController } from './editor-alt'
import { EditorIO, type FileHandle } from './editor-io'
import { OutlineZoomController } from './editor-outline'
import { PillController } from './editor-pill'
import { StatusController } from './editor-status'
import { Find } from './find'
import { Flow } from './flow'
import { type Format, formatLabel, nativeFormat, stem } from './formats'
import { Geometry } from './geometry'
import { InvisiblesOverlay } from './invisibles'
import { linkDialog } from './linkdialog'
import { Local } from './local'
import { mountMarkup } from './markup'
import { asks, focusFirst, menuItems, menuKeys } from './menus'
import { trayOverflow } from './overflow'
import { pageNumberDialog } from './pagenumdialog'
import { pageSetupDialog } from './pagesetup'
import { type Palette, palette, rememberCommand } from './palette'
import { paragraphDialog } from './paragraph'
import { percentMenu } from './percent'
import { pref, prefsPrefix, setPref } from './prefs'
import { Proofing } from './proofing'
import { fromHost } from './proofing/personal'
import { refDialog } from './refdialog'
import { rotationDialog } from './rotdialog'
import { HorizontalRuler } from './ruler'
import { Scope } from './scope'
import { fillShortcuts, matches } from './shortcuts'
import { type Stored, sha256 } from './store'
import { TableHandles } from './table-handles'
import { startTabs, type Tabs } from './tabs'
import { tocDialog } from './tocdialog'
import { tooltips } from './tooltip'

export interface EmbedConfig {
  file: { name: string; bytes: Uint8Array; format: Format }
  readOnly: boolean
  theme: 'light' | 'dark'
  /** Delivers the file to the host. Rejects: not saved. */
  save(
    bytes: Uint8Array,
    format: Format,
    info?: { session?: string; version?: string },
  ): Promise<void>
  onStateChange?(state: { dirty: boolean; saving: boolean; error: string | null }): void
  /** The host's id for the document: crash recovery is kept under it. Without one, there is none. */
  docId?: string
  /** Keeps this editor's preferences apart from other embedded editors on the page. */
  prefsNamespace?: string
  dictionary?: {
    list(): Promise<string[]>
    add(w: string): Promise<void>
    remove(w: string): Promise<void>
  }
  collab?: CollabConfig
  brandColors?: readonly { name: string; hex: string }[]
  documentMaster?: DocumentMasterConfig
}

export interface EditorOptions {
  /** The element the editor is built in (its contents are replaced). */
  root: HTMLElement
  /** The URL of the folder with `fonts/` and `dicts/` (ends with a slash). */
  assets: string
  /** The core's wasm, where the bundler did not put it beside the code. */
  wasm?: string
  /** The Word module's wasm (loaded when a DOCX is opened or written), likewise. */
  docxWasm?: string
  /** The proofing worker's script and wasm, where the bundler did not make them. */
  proofing?: { script?: string; wasm?: string }
  /** The standalone app: the editor owns the page (shortcuts anywhere, a start screen, files on disk). */
  standalone?: boolean
  /** Set: the embed's behaviour (see `EmbedConfig`). */
  embed?: EmbedConfig
  /** The look the editor starts with (the embed's comes with `embed.theme`). */
  theme?: 'light' | 'dark'
  /** Optional stylesheet readiness promise so embed mode can fetch CSS and WASM in parallel. */
  cssReady?: Promise<void>
  /** `textarea`: the hidden-textarea input path (the standalone app's `?input=textarea`). */
  input?: 'textarea'
}

export interface Editor {
  destroy(): void
  /** Deliver the document to the host now (embed); rejects when that failed. */
  save(): Promise<void>
  focus(): void
  setTheme(theme: 'light' | 'dark'): void
  setReadOnly(on: boolean): void
}

const REFUSALS: Record<string, string> = {
  'read-only': 'This document is read-only.',
  "the document changed since; the earlier steps can't be undone":
    'Others have edited the document, so earlier steps cannot be undone.',
  "lists in tables can't be made here yet": 'Lists inside tables are not supported yet.',
  "the first item can't go a level in": 'The first item in a list cannot be indented.',
  "this part of the document can't be edited yet":
    'This part of the document cannot be edited yet.',
  "a selection that leaves or enters a table can't be deleted yet":
    'A selection entering or leaving a table cannot be deleted yet.',
  "a selection across a table can't be deleted yet":
    'A selection spanning a table cannot be deleted yet.',
  'not in a table': 'Cursor is not in a table.',
  unsupported: 'This file is not a supported image. Use PNG, JPEG, GIF, WebP, or SVG.',
  'too-large': 'Image is too large. Images may be at most 20 MB.',
  'no such picture': 'This picture no longer exists.',
  'a picture in a table or a list stays in the line':
    'Images inside tables, lists, or headers stay inline. Move the image to a body paragraph to wrap text.',
  'the table has merged cells here':
    'The table has merged cells here, so this action is not supported yet.',
  "the last row can't be deleted": 'The last row cannot be deleted.',
  "the last column can't be deleted": 'The last column cannot be deleted.',
  'a table needs 1 to 200 rows and 1 to 26 columns':
    'A table must have 1 to 200 rows and 1 to 26 columns.',
}

export async function createEditor(opts: EditorOptions): Promise<Editor> {
  const { assets, embed } = opts
  const standalone = !!opts.standalone
  const scope = new Scope(opts.root, {
    ...(standalone ? { prefix: '' } : {}),
    page: standalone,
    prefPrefix: prefsPrefix(!!embed, embed?.prefsNamespace),
  })
  const geo = new Geometry()
  const root = opts.root
  mountMarkup(scope, embed?.theme ?? opts.theme)
  root.dataset.mode = embed ? 'embed' : 'standalone'
  if (embed) root.dataset.loading = ''
  const announce = announcer(scope)
  let locked = embed?.readOnly ?? false
  let viewOnly = false
  let readOnly = locked
  let destroyed = false
  const cleanups: (() => void)[] = []
  let coreRef: Core | null = null

  /** Run each cleanup inside its own try/catch so a dead/crashed subsystem never aborts teardown. */
  function destroy(): void {
    if (destroyed) return
    destroyed = true
    for (const f of cleanups.splice(0).reverse()) {
      try {
        f()
      } catch {
        // What it undid is gone with the page.
      }
    }
    try {
      clearLastCopy()
    } catch {
      // Nothing to clear.
    }
    // The browser copy is written (from the session) while the scope is undone: the session goes after.
    scope.dispose()
    try {
      coreRef?.dispose()
    } catch {
      // Core already freed or dead.
    }
    root.replaceChildren()
    root.classList.remove('skriv-root')
    for (const k of ['theme', 'mode', 'input', 'readonly', 'anchors', 'start', 'phone', 'loading'])
      delete root.dataset[k]
  }

  try {
    return await build()
  } catch (e) {
    destroy()
    throw e
  }

  async function build(): Promise<Editor> {
    if (standalone) root.dataset.start = ''
    const $ = <T extends HTMLElement = HTMLElement>(id: string) => scope.$<T>(id)
    if (embed) $('welcome').hidden = true

    const ui = {
      title: $('title'),
      state: $('state'),
      stateText: $('state-text'),
      open: $<HTMLButtonElement>('open'),
      save: $<HTMLButtonElement>('save'),
      welcomeOpen: $<HTMLButtonElement>('welcome-open'),
      welcomeNew: $<HTMLButtonElement>('welcome-new'),
      file: $<HTMLInputElement>('file'),
      zoomFit: $<HTMLButtonElement>('zoom-fit'),
      toggleOutline: $<HTMLButtonElement>('toggle-outline'),
      viewBtn: $<HTMLButtonElement>('view-btn'),
      viewMenu: $('view-menu'),
      ruler: $('ruler'),
      outline: $('outline'),
      outlineList: $('outline-list'),
      outlineFoot: $('outline-foot'),
      outlineTocBtn: $<HTMLButtonElement>('outline-toc'),
      pillToTable: $<HTMLButtonElement>('pill-to-table'),
      tableBar: $('table-bar'),
      tblBarText: $<HTMLButtonElement>('tbl-bar-text'),
      tblBarRow: $<HTMLButtonElement>('tbl-bar-row'),
      tblBarCol: $<HTMLButtonElement>('tbl-bar-col'),
      tblBarHeader: $<HTMLButtonElement>('tbl-bar-header'),
      tblBarMerge: $<HTMLButtonElement>('tbl-bar-merge'),
      tblBarSplit: $<HTMLButtonElement>('tbl-bar-split'),
      tblBarBg: $<HTMLButtonElement>('tbl-bar-bg'),
      tblBarBorder: $<HTMLButtonElement>('tbl-bar-border'),
      tblBarDelete: $<HTMLButtonElement>('tbl-bar-delete'),
      ctxMenu: $('ctx-menu'),
      pasteChip: $('paste-chip'),
      pasteKeep: $<HTMLButtonElement>('paste-keep'),
      pastePlain: $<HTMLButtonElement>('paste-plain'),
      pasteClose: $<HTMLButtonElement>('paste-close'),
      tocBar: $('toc-bar'),
      tocBarLabel: $('toc-bar-label'),
      tocBarUpdate: $<HTMLButtonElement>('toc-bar-update'),
      tocBarConfig: $<HTMLButtonElement>('toc-bar-config'),
      tocBarRemove: $<HTMLButtonElement>('toc-bar-remove'),
      hfBar: $('hf-bar'),
      hfBarLabel: $('hf-bar-label'),
      hfBarInsertImg: $<HTMLButtonElement>('hf-bar-insert-img'),
      hfBarInsertPn: $<HTMLButtonElement>('hf-bar-insert-pn'),
      hfBarPn: $<HTMLButtonElement>('hf-bar-pn'),
      hfBarSwitch: $<HTMLButtonElement>('hf-bar-switch'),
      hfBarRemove: $<HTMLButtonElement>('hf-bar-remove'),
      hfBarClose: $<HTMLButtonElement>('hf-bar-close'),
      hfGuide: $('hf-guide'),
      hfGuideTag: $('hf-guide-tag'),
      scroller: $('scroller'),
      find: $('find'),
      welcome: $('welcome'),
      samples: $('samples'),
      resume: $('resume'),
      resumeText: $('resume-text'),
      resumeBtn: $<HTMLButtonElement>('resume-btn'),
      recent: $('recent'),
      recentList: $('recent-list'),
      stLocal: $('st-local'),
      error: $('error'),
      doc: $('doc'),
      stPage: $('st-page'),
      stWords: $('st-words'),
      stNote: $('st-note'),
      stCollab: $('st-collab'),
      stSave: $('st-save'),
      stMode: $('st-mode'),
      mode: $<HTMLButtonElement>('mode'),
      stOmitted: $<HTMLButtonElement>('st-omitted'),
      stFormat: $('st-format'),
      stProofing: $<HTMLButtonElement>('st-proofing'),
      stLang: $('st-lang'),
      omittedPanel: $('omitted-panel'),
      drop: $('drop'),
      pill: $('pill'),
      pillText: $('pill-text'),
      pillPic: $('pill-pic'),
      styleBtn: $<HTMLButtonElement>('style-btn'),
      styleName: $('style-name'),
      styleDirect: $('style-direct'),
      styleMenu: $('style-menu'),
      formatBtn: $<HTMLButtonElement>('format-btn'),
      formatMenu: $('format-menu'),
      fileBtn: $<HTMLButtonElement>('file-btn'),
      fileMenu: $('file-menu'),
      paletteBtn: $<HTMLButtonElement>('palette-btn'),
      tableBtn: $<HTMLButtonElement>('table-btn'),
      tableMenu: $('table-menu'),
      insertBtn: $<HTMLButtonElement>('insert-btn'),
      insertMenu: $('insert-menu'),
      moreBtn: $<HTMLButtonElement>('more-btn'),
      moreMenu: $('more-menu'),
      altEditor: $('alt-editor'),
      altText: $<HTMLTextAreaElement>('alt-text'),
      altSave: $<HTMLButtonElement>('alt-save'),
      altCancel: $<HTMLButtonElement>('alt-cancel'),
      picW: $<HTMLInputElement>('pic-w'),
      picH: $<HTMLInputElement>('pic-h'),
      picKeep: $<HTMLInputElement>('pic-keep'),
      pictureInput: $<HTMLInputElement>('picture-input'),
    }
    const pagesEl = ui.doc.querySelector('.pages') as HTMLElement
    const flowEl = ui.doc.querySelector('.flow') as HTMLElement
    const overlay = ui.doc.querySelector('.overlay') as HTMLElement
    const num = new Intl.NumberFormat('en-US')

    let current: Doc | null = null
    let flow: Flow | null = null
    let editing: Editing | null = null
    let collab: CollabHandle | null = null
    let tabs: Tabs | null = null
    const disposers: (() => void)[] = []
    const selectionSubs = new Set<() => void>()
    const updateSubs = new Set<() => void>()

    const core = await start(assets, opts.wasm, opts.docxWasm).catch((e: unknown) => {
      delete root.dataset.loading
      ui.error.textContent = `skriv could not start: ${String(e)}`
      ui.error.hidden = false
      throw e
    })
    if (opts.cssReady) await opts.cssReady
    if (destroyed) {
      core.dispose()
      throw new Error('skriv destroyed while loading')
    }
    coreRef = core
    const session = core.session

    let status!: StatusController
    const local = await Local.create(
      session,
      { status: (s) => status.showLocal(s), note: (m) => status.note(m) },
      {
        scope,
        ...(embed ? { disabled: !embed.docId, ...(embed.docId ? { id: embed.docId } : {}) } : {}),
      },
    )

    status = new StatusController({
      scope,
      announce,
      local,
      num,
      isDestroyed: () => destroyed,
      ui,
    })
    cleanups.push(() => status.dispose())

    // ------------------------------------------------------------- proofing & find

    const proofing = new Proofing({
      scope,
      source: { base: assets, ...opts.proofing },
      get disabled() {
        return readOnly
      },
      ...(embed?.dictionary ? { dictionary: fromHost(embed.dictionary) } : {}),
      overlay,
      scroller: ui.scroller,
      docEl: ui.doc,
      state: showProofing,
      note: (m) => status.note(m),
      after: core.fonts.background,
    })
    cleanups.push(() => proofing.dispose())

    function showProofing(): void {
      const on = proofing.on
      ui.stProofing.setAttribute('aria-pressed', `${on}`)
      ui.stProofing.textContent = !on
        ? 'Spell check: off'
        : proofing.state === 'failed'
          ? 'Spell check: unavailable'
          : proofing.state === 'loading'
            ? 'Spell check: loading dictionaries…'
            : 'Spell check: Danish and English'
    }
    function toggleProofing(): void {
      proofing.setEnabled(!proofing.on)
      showProofing()
    }
    ui.scroller.addEventListener('scroll', () => proofing.schedule(120), { passive: true })
    ui.scroller.addEventListener('scroll', () => find.schedule(), { passive: true })
    showProofing()

    const find = new Find({
      scope,
      announce,
      get readOnly() {
        return readOnly
      },
      overlay,
      scroller: ui.scroller,
      docEl: ui.doc,
      isDead: () => destroyed || core.guard.dead,
      note: (m) => status.note(m),
      layout() {
        editing?.measure()
        editing?.draw(false)
        proofing.schedule(0)
      },
    })
    cleanups.push(() => find.dispose())

    // ------------------------------------------------------------- controllers

    let cancelWords: (() => void) | null = null
    let cancelOutline: (() => void) | null = null
    let cancelRelayout: (() => void) | null = null
    let lastEdit = 0
    let percentEdited = false

    const clearDocTimers = () => {
      cancelWords?.()
      cancelWords = null
      cancelOutline?.()
      cancelOutline = null
      cancelRelayout?.()
      cancelRelayout = null
    }
    cleanups.push(clearDocTimers)

    const invisibles = new InvisiblesOverlay({
      scope,
      overlay,
      scroller: ui.scroller,
      docEl: ui.doc,
      getDoc: () => current,
    })
    cleanups.push(() => invisibles.dispose())

    const rulerPref = pref('ruler', scope)
    let rulerEnabled = rulerPref !== '0'
    const ruler = new HorizontalRuler(
      scope,
      ui.ruler,
      () => current,
      () => editing,
      () => ui.doc,
    )
    ruler.setVisible(false)

    const tableHandles = new TableHandles(
      scope,
      overlay,
      () => current,
      () => editing,
    )

    const outlineZoom = new OutlineZoomController({
      scope,
      geo,
      root,
      num,
      getDoc: () => current,
      getFlow: () => flow,
      getEditing: () => editing,
      isDestroyed: () => destroyed,
      isDead: () => core.guard.dead,
      isReadOnly: () => readOnly,
      onTocAction: (hasToc) => {
        if (hasToc) runById('toc-update')
        else tocDlg.open(false)
      },
      onZoomed: () => {
        proofing.refresh()
        find.refresh()
        invisibles.schedule()
        ruler.sync()
        tableHandles.sync()
      },
      syncButtons: () => syncButtons(),
      ui,
    })
    cleanups.push(() => outlineZoom.dispose())

    const pill = new PillController({
      scope,
      announce,
      num,
      proofing,
      getDoc: () => current,
      getEditing: () => editing,
      getLastEdit: () => lastEdit,
      isDead: () => core.guard.dead,
      cmdCtx: () => cmdCtx(),
      runById: (id, arg) => runById(id, arg),
      closeNav: () => closeNav(),
      syncButtons: () => syncButtons(),
      ui,
    })
    cleanups.push(() => pill.dispose())

    const alt = new AltPictureController({
      announce,
      note: (m) => status.note(m),
      getDoc: () => current,
      getEditing: () => editing,
      isReadOnly: () => readOnly,
      isDestroyed: () => destroyed,
      isDead: () => core.guard.dead,
      closeMenus: () => {
        pill.closeMenu(false)
        closeNav()
      },
      ui,
    })

    const io = new EditorIO({
      scope,
      core,
      geo,
      local,
      assets,
      standalone,
      embed,
      announce,
      note: (m) => status.note(m),
      showError: (m) => status.showError(m),
      setSaved: (saved, text) => status.setSaved(saved, text),
      getDoc: () => current,
      getEditing: () => editing,
      getCollab: () => collab,
      getTabs: () => tabs,
      isReadOnly: () => readOnly,
      isDestroyed: () => destroyed,
      insertPictures: (files, at) => alt.insertFiles(files, at),
      onBeforeOpen: () => clearDocTimers(),
      onOpened: (doc, bytes, name, fh, restored, origin) =>
        finishOpen(doc, bytes, name, fh, restored, origin),
      ui,
    })
    cleanups.push(() => io.dispose())

    // ------------------------------------------------------------- company master

    const STANDALONE_MASTER_LOGO = new TextEncoder().encode(
      `<svg xmlns="http://www.w3.org/2000/svg" width="84" height="22" viewBox="0 0 84 22"><rect width="84" height="22" rx="4" fill="#255e86"/><text x="42" y="15" text-anchor="middle" font-family="sans-serif" font-size="11" font-weight="700" fill="#ffffff" letter-spacing="0.4">Frank&amp;</text></svg>`,
    )

    const STANDALONE_MASTER: DocumentMasterConfig = {
      name: 'Frank& Company Master',
      font: 'Carlito',
      headingColor: '#255e86',
      logoPlace: 'footer',
      logoBytes: STANDALONE_MASTER_LOGO,
      footerText: 'Frank& · Company Document',
      pageNumbers: 'of',
      differentFirstPage: false,
      tocPreset: 'modern',
      tocColor: '#255e86',
      autoApply: false,
    }

    let cachedMasterLogo: { url: string; bytes: Uint8Array | null } | null = null

    function resolveMaster(): DocumentMasterConfig | null {
      if (embed?.documentMaster) return embed.documentMaster
      return standalone ? STANDALONE_MASTER : null
    }

    async function resolveMasterLogo(master: DocumentMasterConfig): Promise<Uint8Array | null> {
      if (master.logoPlace === 'none') return null
      if (master.logoBytes && master.logoBytes.byteLength > 0) return master.logoBytes
      const url = master.logoUrl?.trim()
      if (!url) return null
      if (cachedMasterLogo && cachedMasterLogo.url === url) return cachedMasterLogo.bytes
      try {
        const res = await fetch(url, { credentials: 'same-origin' })
        if (!res.ok) {
          cachedMasterLogo = { url, bytes: null }
          return null
        }
        const bytes = new Uint8Array(await res.arrayBuffer())
        cachedMasterLogo = { url, bytes: bytes.byteLength > 0 ? bytes : null }
        return cachedMasterLogo.bytes
      } catch {
        return null
      }
    }

    async function applyCompanyMaster(silent = false): Promise<void> {
      const master = resolveMaster()
      if (!master || !editing || !current || readOnly || destroyed || core.guard.dead) return
      const targetDoc = current
      const logo = await resolveMasterLogo(master)
      if (destroyed || current !== targetDoc || !editing) return
      const spec: DocumentMasterSpec = {
        font: master.font ?? 'Carlito',
        heading_color: master.headingColor ?? '#255e86',
        logo_place: master.logoPlace ?? 'footer',
        footer_text: master.footerText ?? '',
        page_numbers: master.pageNumbers ?? 'of',
        different_first_page: master.differentFirstPage === true,
        toc_preset: master.tocPreset ?? 'modern',
        toc_color: master.tocColor ?? master.headingColor ?? '#255e86',
      }
      if (editing.applyDocumentMaster(spec, logo, performance.now())) {
        syncContextBars()
        if (!silent) {
          const msg = master.name ? `Applied ${master.name}` : 'Company master applied'
          status.note(msg)
          announce(msg)
        }
      }
    }

    // ------------------------------------------------------------- open completion

    function finishOpen(
      doc: Doc,
      bytes: Uint8Array,
      name: string,
      h: FileHandle | null,
      restored?: Stored,
      origin?: string,
    ): void {
      const previous = current
      current = doc
      ui.error.hidden = true
      ui.welcome.hidden = true
      delete root.dataset.start
      ui.doc.hidden = false
      ui.save.hidden = false
      ui.pill.hidden = false
      ui.viewBtn.disabled = false
      ui.formatBtn.disabled = false
      pill.closeMenu(false)
      closeNav()
      alt.close(false)
      ui.tableBtn.disabled = false
      ui.insertBtn.disabled = false
      ui.mode.disabled = false
      const title = doc.summary.title ?? stem(name)
      ui.title.textContent = title
      if (standalone) scope.document.title = `${title} — skriv`
      syncButtons()
      pill.resetCaret()
      outlineZoom.resetScrollCache()
      ui.stFormat.textContent = formatLabel(nativeFormat(session, name))
      status.showOmissions(doc.summary.omitted, doc.importNotes)
      status.updateWords(doc)
      outlineZoom.buildOutline()
      geo.setScale(outlineZoom.scaleNow())
      if (!flow) {
        flow = new Flow(doc, ui.doc, pagesEl, flowEl)
        flow.onAnchors = (n) => outlineZoom.showAnchorsButton(n)
      }
      flow.reset(doc)
      outlineZoom.showZoom()
      ui.scroller.scrollTop = 0
      if (!editing) editing = new Editing(host(), doc, flow)
      editing.reset(doc, flow)
      ui.stProofing.hidden = readOnly
      proofing.open(doc, editing)
      find.attach(doc, editing)
      previous?.dispose()
      if (import.meta.env.DEV && standalone)
        Object.assign(window, {
          skriv: {
            doc,
            editing,
            flow,
            session,
            fonts: core.fonts,
            proofing,
            find,
            local,
            print: io.printStats,
            clipboard: { htmlToBlocks, blocksToHtml },
          },
        })
      if (standalone) editing.focus()
      local.begin({ name, title, odt: bytes, handle: h, restored, ...(origin ? { origin } : {}) })
      if (standalone) startTabSync()
      if (!embed) status.setSaved(!session.edited())
      syncUndoButtons()
      outlineZoom.onScroll()
      outlineZoom.openOutline(doc)
      ruler.setVisible(rulerEnabled && !readOnly)
      invisibles.schedule()
      tableHandles.sync()
      syncContextBars()
      syncButtons()
      delete root.dataset.loading
      core.fonts.startBackground()
      // Auto-apply Company Document Master to brand-new blank documents when enabled.
      if (
        embed?.documentMaster?.autoApply &&
        !readOnly &&
        !restored &&
        doc.summary.words === 0 &&
        doc.pages.length === 1
      ) {
        const imgs = doc.images[0] ?? []
        const furn = doc.furniture[0]
        if (
          imgs.length === 0 &&
          (!furn || (furn.lines.length === 0 && (furn.images?.length ?? 0) === 0))
        ) {
          void applyCompanyMaster(true)
        }
      }
    }

    // ------------------------------------------------------------- Editing host

    function host() {
      return {
        scope,
        get readOnly() {
          return readOnly
        },
        ...(opts.input ? { input: opts.input } : {}),
        docEl: ui.doc,
        flowEl,
        overlay,
        scroller: ui.scroller,
        pillPic: ui.pillPic,
        obscured(x0: number, x1: number) {
          const view = ui.scroller.getBoundingClientRect()
          let top = view.top
          let bottom = view.bottom
          if (!ui.pill.hidden) bottom = Math.min(bottom, ui.pill.getBoundingClientRect().top)
          if (!ui.find.hidden) {
            const f = ui.find.getBoundingClientRect()
            if (x1 > f.left && x0 < f.right) top = Math.max(top, f.bottom)
          }
          return { top, bottom }
        },
        changed(out: Outcome, touched: Set<string>, remote?: boolean) {
          lastEdit = performance.now()
          percentEdited = true
          if (embed) io.edited(remote)
          else status.setSaved(false)
          local.edited()
          for (const f of [...updateSubs]) f()
          syncUndoButtons()
          const doc = current
          if (!doc) return
          proofing.onEdit(touched, out.caret)
          if (out.structural || out.dirty.length > 0) proofing.refresh()
          find.onEdit()
          if (out.structural || out.dirty.length > 0) find.refresh()
          invisibles.schedule()
          ruler.sync()
          tableHandles.sync()
          hidePasteChip()
          const p = doc.paras[out.caret[0]]
          if (out.structural) {
            cancelOutline?.()
            cancelOutline = null
            outlineZoom.buildOutline()
          } else if (p?.h) {
            cancelOutline?.()
            cancelOutline = scope.timeout(() => {
              cancelOutline = null
              if (current !== doc || destroyed || core.guard.dead) return
              doc.outline = JSON.parse(doc.s.outline())
              outlineZoom.buildOutline()
            }, 200)
          }
          cancelWords?.()
          cancelWords = scope.timeout(() => {
            cancelWords = null
            if (current !== doc || destroyed || core.guard.dead) return
            doc.readSummary()
            status.updateWords(doc)
            outlineZoom.syncOutlineFooter()
            outlineZoom.onScroll()
            syncContextBars()
          }, 400)
        },
        fonts: core.fonts,
        refused(why: string) {
          const msg = REFUSALS[why]
          if (msg) status.note(msg)
        },
        save: () => void io.save(),
        onCompositionEnd: () => io.onCompositionEnd(),
        selection: () => {
          pill.schedule()
          syncContextBars()
          ruler.sync()
          tableHandles.sync()
          for (const f of [...selectionSubs]) f()
          const wasEdited = percentEdited
          percentEdited = false
          pct.sync(wasEdited)
        },
        preKey: (e: KeyboardEvent) => pct.key(e),
        announce,
        insertLink: () => links.open(),
        pictures: (files: File[], at: Pos | null) => void alt.insertFiles(files, at),
        rotation: (deg: number) => rotation.open(deg),
        picSize: () => alt.open(true),
        caption: (d: { label: string; above: boolean }) => captions.open(d),
        reference: () => refs.open(),
        contextMenu: (x: number, y: number, inTable: boolean) => openContextMenu(x, y, inTable),
        onRichPaste: (plainText: string) => showPasteChip(plainText),
        onReflow: () => {
          proofing.refresh()
          find.refresh()
          invisibles.schedule()
        },
      }
    }

    // ------------------------------------------------------------- commands & menus

    for (const b of [ui.styleBtn, ui.viewBtn, ui.formatBtn, ui.tableBtn, ui.insertBtn, ui.fileBtn])
      b.addEventListener('mousedown', (e) => e.preventDefault())

    const actions: Actions = {
      open: () => void io.pick(),
      newDocument: () => void io.newDocument(),
      save: () => void io.save(),
      saveAs: (f) => void io.saveAs(f),
      print: (pdf) => void io.printDocument(pdf),
      exportPdf: () => void io.exportPdf(),
      keys: () => keys.open(),
      versions: () => collab?.openVersions?.(),
      paragraph: () => para.open(),
      pageSetup: () => pageSetup.open(),
      pageNumbers: () => pageNumbers.open(),
      applyMaster: () => void applyCompanyMaster(false),
      headerFooter: (kind) => {
        editing?.openHeaderFooter(kind)
        syncContextBars()
      },
      tocDialog: (configure) => tocDlg.open(configure ?? !!current?.hasToc()),
      link: () => links.open(),
      date: () => dates.open(),
      reference: () => refs.open(),
      chars: () => chars.open(),
      dictionary: () => proofing.openDictionary(() => editing?.focus()),
      pickPicture: () => ui.pictureInput.click(),
      altEditor: (size) => alt.open(size),
      toggleOutline: () => outlineZoom.toggleOutline(),
      toggleAnchors: () => outlineZoom.toggleAnchors(),
      toggleInvisibles: () => {
        invisibles.toggle()
        syncButtons()
      },
      toggleRuler: () => {
        rulerEnabled = !rulerEnabled
        setPref('ruler', rulerEnabled ? '1' : '0', scope)
        ruler.setVisible(rulerEnabled && !!current && !readOnly)
        syncButtons()
      },
      zoom: (z) =>
        z === 'in' || z === 'out'
          ? outlineZoom.zoomBy(z)
          : outlineZoom.rezoom(z === 'fit' ? null : z / 100),
      find: (replace) => find.show(replace),
      toggleProofing: () => toggleProofing(),
      get outlineShown() {
        return outlineZoom.outlineShown
      },
      get anchorsShown() {
        return outlineZoom.anchorsShown
      },
      get invisiblesShown() {
        return invisibles.on
      },
      get rulerShown() {
        return rulerEnabled && ruler.isVisible()
      },
      get hasAnchors() {
        return outlineZoom.hasAnchors
      },
      get hasMaster() {
        return resolveMaster() !== null
      },
      get proofingOn() {
        return proofing.on
      },
    }

    function cmdCtx(): Ctx {
      return {
        ed: current ? editing : null,
        doc: current,
        readOnly,
        embed: !!embed,
        versions: !!collab?.openVersions,
        app: actions,
        scope,
        ...(embed?.brandColors ? { brandColors: embed.brandColors } : {}),
        say: (m) => status.note(m),
      }
    }

    function runCommand(cmd: Command, arg?: string): void {
      const c = cmdCtx()
      const why = cmd.enabled(c)
      if (why !== true) {
        status.note(`${nameOf(cmd, c)}: ${why}`)
        return
      }
      rememberCommand(cmd.id, scope)
      const failed = (e: unknown) =>
        status.note(
          `Could not run "${nameOf(cmd, c)}": ${e instanceof Error ? e.message : String(e)}`,
        )
      try {
        const r = cmd.run(c, arg)
        if (r instanceof Promise) r.catch(failed)
      } catch (e) {
        failed(e)
      }
    }

    function runById(id: string, arg?: string): void {
      const cmd = registry.get(id)
      if (cmd) runCommand(cmd, arg)
    }

    const toolbar = scope.queryAll<HTMLButtonElement>('[data-command]')
    const undoRedoButtons = toolbar.filter(
      (b) => b.dataset.command === 'undo' || b.dataset.command === 'redo',
    )
    for (const b of toolbar) {
      const cmd = registry.get(b.dataset.command ?? '')
      if (!cmd) continue
      if (cmd.edits) b.addEventListener('mousedown', (e) => e.preventDefault())
      b.addEventListener('click', () => {
        runCommand(cmd)
        if (cmd.edits) editing?.focus()
      })
    }

    function syncUndoButtons(): void {
      const c = cmdCtx()
      for (const b of undoRedoButtons) {
        const cmd = registry.get(b.dataset.command ?? '')
        if (cmd) b.disabled = cmd.enabled(c) !== true
      }
    }

    function syncButtons(): void {
      const c = cmdCtx()
      for (const b of toolbar) {
        const cmd = registry.get(b.dataset.command ?? '')
        if (!cmd) continue
        b.disabled = cmd.enabled(c) !== true
        if (cmd.check) b.setAttribute('aria-pressed', `${cmd.check.on(c)}`)
      }
    }

    const pal: Palette = palette({
      scope,
      registry,
      ctx: cmdCtx,
      announce,
      run: (cmd, arg) => runCommand(cmd, arg),
      focusDocument: () => focus(),
    })
    ui.paletteBtn.addEventListener('click', () => pal.open())
    scope.on(
      scope.window,
      'keydown',
      (e) => {
        if (!matches(e, 'palette') || !scope.owns(e)) return
        e.preventDefault()
        e.stopPropagation()
        e.stopImmediatePropagation()
        if (pal.isOpen) pal.close()
        else if (!scope.root.querySelector('dialog[open]')) {
          pill.closeMenu(false)
          closeNav()
          pct.close()
          pal.open()
        }
      },
      true,
    )

    const pct = percentMenu({
      scope,
      registry,
      ctx: cmdCtx,
      announce,
      editing: () => (current ? editing : null),
      run: (cmd, arg) => runCommand(cmd, arg),
    })

    type NavId = keyof typeof MENUS
    interface Nav {
      btn: HTMLButtonElement
      el: HTMLElement
    }
    const nav: Record<NavId | 'more', Nav> = {
      file: { btn: ui.fileBtn, el: ui.fileMenu },
      view: { btn: ui.viewBtn, el: ui.viewMenu },
      format: { btn: ui.formatBtn, el: ui.formatMenu },
      table: { btn: ui.tableBtn, el: ui.tableMenu },
      insert: { btn: ui.insertBtn, el: ui.insertMenu },
      more: { btn: ui.moreBtn, el: ui.moreMenu },
    }

    function closeNav(refocus = false, only?: Nav): void {
      for (const m of Object.values(nav)) {
        if ((only && only !== m) || m.el.hidden) continue
        m.el.hidden = true
        m.btn.setAttribute('aria-expanded', 'false')
        if (refocus) m.btn.focus()
      }
    }

    function openNav(id: NavId): void {
      if (id !== 'file' && !editing) return
      pill.closeMenu(false)
      closeNav()
      pct.close()
      const m = nav[id]
      m.el.replaceChildren(
        ...menuItems(MENUS[id], {
          scope,
          registry,
          ctx: cmdCtx(),
          pick(cmd) {
            closeNav()
            if (asks(cmd) && cmd.enabled(cmdCtx()) === true) {
              pal.open(undefined, cmd)
              return
            }
            editing?.focus()
            runCommand(cmd)
          },
          more() {
            closeNav()
            pal.open(MENUS[id].group)
          },
        }),
      )
      m.el.hidden = false
      m.btn.setAttribute('aria-expanded', 'true')
      focusFirst(m.el, m.btn)
    }

    for (const id of Object.keys(MENUS) as NavId[]) {
      const m = nav[id]
      m.btn.addEventListener('click', () => {
        if (m.el.hidden) openNav(id)
        else closeNav(true, m)
      })
      m.el.addEventListener(
        'keydown',
        menuKeys(m.el, scope, (byEscape) => {
          if (byEscape && id === 'file') closeNav(true, m)
          else {
            closeNav(false, m)
            if (byEscape) editing?.focus()
          }
        }),
      )
    }

    scope.on(scope.window, 'pointerdown', (e) => {
      if (!ui.pill.contains(e.target as Node)) pill.closeMenu(false)
      if (!ui.ctxMenu.contains(e.target as Node)) closeContextMenu()
      for (const m of Object.values(nav))
        if (!m.btn.parentElement?.contains(e.target as Node)) closeNav(false, m)
    })

    const tray = scope.root.querySelector<HTMLElement>('.tray')
    if (tray) {
      const overflow = trayOverflow({
        scope,
        tray,
        wrap: $('more-wrap'),
        button: ui.moreBtn,
        menu: ui.moreMenu,
        opening() {
          pill.closeMenu(false)
          closeNav()
          pct.close()
        },
        closeMenuOf(btn) {
          const id = (Object.keys(MENUS) as NavId[]).find((k) => nav[k].btn === btn)
          if (id) closeNav(false, nav[id])
        },
        openMenuOf(btn) {
          const id = (Object.keys(MENUS) as NavId[]).find((k) => nav[k].btn === btn)
          if (id) pal.open(MENUS[id].group)
        },
      })
      cleanups.push(() => overflow.stop())
    }

    // ------------------------------------------------------------- read-only & view

    function applyReadOnly(): void {
      if (readOnly) root.dataset.readonly = ''
      else delete root.dataset.readonly
      ui.styleBtn.disabled = readOnly
      ui.stMode.hidden = !readOnly
      ui.mode.setAttribute('aria-pressed', `${readOnly}`)
      ui.mode.disabled = !current
      if (locked) ui.mode.setAttribute('aria-disabled', 'true')
      else ui.mode.removeAttribute('aria-disabled')
      ui.mode.dataset.tip = locked
        ? 'Read-only (locked by host)'
        : readOnly
          ? 'Switch to editing'
          : 'Switch to read-only view'
      pill.closeMenu(false)
      closeNav()
      pct.close()
      alt.close(false)
      find.syncReadOnly(readOnly)
      io.resumeAutosaveIfDirty()
      if (current) current.readOnly = readOnly
      const dead = core.guard.dead
      editing?.setReadOnly(dead)
      proofing.disabledChanged()
      ui.stProofing.hidden = readOnly || !current
      showProofing()
      ruler.setVisible(rulerEnabled && !!current && !readOnly)
      tableHandles.sync()
      outlineZoom.syncOutlineFooter()
      syncContextBars()
      if (!dead) syncButtons()
    }

    function setReadOnly(on: boolean): void {
      if (destroyed || (on === locked && readOnly === (locked || viewOnly))) return
      locked = on
      readOnly = locked || viewOnly
      applyReadOnly()
    }

    ui.mode.addEventListener('click', () => {
      if (locked || !current) return
      if (!viewOnly && alt.isOpen) {
        alt.save()
        if (alt.isOpen) return
      }
      viewOnly = !viewOnly
      readOnly = viewOnly
      applyReadOnly()
      announce(readOnly ? 'Read-only' : 'Editing')
      editing?.focus()
    })

    function focus(): void {
      if (current && editing) editing.focus()
      else ui.fileBtn.focus()
    }

    function setTheme(theme: 'light' | 'dark'): void {
      root.dataset.theme = theme
    }

    // ------------------------------------------------------------- dialogs & regions

    const getEd = () => (current ? editing : null)
    const fallbackFocus = () => ui.fileBtn.focus()
    const keys = keysDialog(scope, focus)
    const para = paragraphDialog(scope, announce, getEd, fallbackFocus)
    const pageNumbers = pageNumberDialog(scope, announce, getEd, fallbackFocus)
    const pageSetup = pageSetupDialog(scope, announce, getEd, fallbackFocus, () =>
      pageNumbers.open(),
    )
    const tocDlg = tocDialog(scope, announce, getEd, fallbackFocus, () => resolveMaster())
    const links = linkDialog(scope, announce, getEd, fallbackFocus)

    let tableBarAsText = false
    let wasInTable = false

    function syncContextBars(): void {
      const doc = current
      const ed = editing
      if (!doc || !ed || readOnly || destroyed || core.guard.dead) {
        ui.pill.dataset.mode = 'text'
        ui.pillText.hidden = false
        ui.pillPic.hidden = true
        ui.tocBar.hidden = true
        ui.hfBar.hidden = true
        ui.tableBar.hidden = true
        ui.pillToTable.hidden = true
        ui.hfGuide.hidden = true
        delete ui.doc.dataset.hf
        delete ui.doc.dataset.painter
        return
      }
      if (ed.isFormatPainting()) ui.doc.dataset.painter = 'on'
      else delete ui.doc.dataset.painter
      const hasPic = !!ed.selectedPicture() && !ed.isCropping()
      const hfKind = ed.currentHfKind()
      const inHf = hfKind !== null
      const inToc = !inHf && !hasPic && ed.inToc()
      const inTable = !inHf && !hasPic && !inToc && doc.inTable(ed.head[0])
      if (!inTable) tableBarAsText = false
      else if (!wasInTable) tableBarAsText = false
      wasInTable = inTable
      const showTable = inTable && !tableBarAsText
      const mode = hasPic ? 'picture' : inHf ? 'hf' : inToc ? 'toc' : showTable ? 'table' : 'text'
      ui.pill.dataset.mode = mode
      ui.pillText.hidden = mode !== 'text'
      ui.pillPic.hidden = mode !== 'picture'
      ui.hfBar.hidden = mode !== 'hf'
      ui.tocBar.hidden = mode !== 'toc'
      ui.tableBar.hidden = mode !== 'table'
      ui.pillToTable.hidden = !(inTable && mode === 'text')
      if (mode !== 'text') pill.closeMenu(false)
      if (inTable) {
        const tinfo = doc.tableInfo(ed.head[0])
        ui.tblBarHeader.setAttribute('aria-pressed', `${(tinfo?.header_rows ?? 0) > 0}`)
        ui.tblBarSplit.disabled = !tinfo || (tinfo.colspan <= 1 && tinfo.rowspan <= 1)
      }
      ui.hfGuide.hidden = !inHf
      if (inHf) {
        const isFooter = hfKind === 'footer'
        ui.doc.dataset.hf = hfKind
        ui.hfBarLabel.textContent = isFooter ? 'Footer' : 'Header'
        ui.hfBarSwitch.textContent = isFooter ? 'Go to header' : 'Go to footer'
        ui.hfGuideTag.textContent = isFooter ? 'Footer' : 'Header'
        ui.hfGuide.dataset.kind = hfKind
        const page = Math.max(0, ed.doc.hfPage)
        const px = ed.doc.geo.px
        const pageTop = ed.doc.geo.pageTop(page)
        const pageW = ed.doc.geo.pageWidth(page)
        const pageH = ed.doc.geo.pageHeight(page)
        const fLines = ed.doc.furniture[page]?.lines ?? []
        const loc = ed.doc.locate(ed.head[0], ed.head[1]) as unknown as number[]
        const hasLoc = loc.length >= 5 && loc[0] === page
        const caretTopPx = hasLoc ? (loc[3] as number) * px : pageH
        const caretBotPx = hasLoc ? ((loc[3] as number) + (loc[4] as number)) * px : 0
        if (isFooter) {
          const minLineTop = fLines
            .filter((l) => l.id.startsWith('hf:f') || l.y * px >= pageH / 2)
            .reduce((m, l) => Math.min(m, l.y * px), caretTopPx)
          const zoneTop = Math.max(
            0,
            Math.min(pageH - Math.max(44, ed.doc.spec.bottom * px), minLineTop - 10),
          )
          Object.assign(ui.hfGuide.style, {
            left: '0px',
            width: `${Math.round(pageW)}px`,
            top: `${Math.round(pageTop + zoneTop)}px`,
            height: `${Math.round(pageH - zoneTop)}px`,
          })
        } else {
          const maxLineBot = fLines
            .filter((l) => l.id.startsWith('hf:h') || l.y * px < pageH / 2)
            .reduce((m, l) => Math.max(m, (l.y + l.h) * px), caretBotPx)
          const zoneH = Math.max(44, ed.doc.spec.top * px, maxLineBot + 10)
          Object.assign(ui.hfGuide.style, {
            left: '0px',
            width: `${Math.round(pageW)}px`,
            top: `${Math.round(pageTop)}px`,
            height: `${Math.round(zoneH)}px`,
          })
        }
      } else {
        delete ui.doc.dataset.hf
      }
      if (inToc) {
        const stale = doc.tocIsStale()
        ui.tocBarLabel.textContent = stale
          ? 'Table of contents · update needed'
          : 'Table of contents'
        ui.tocBarUpdate.classList.toggle('is-stale', stale)
      }
    }

    for (const b of [
      ui.tocBarUpdate,
      ui.tocBarConfig,
      ui.tocBarRemove,
      ui.hfBarInsertImg,
      ui.hfBarInsertPn,
      ui.hfBarPn,
      ui.hfBarSwitch,
      ui.hfBarRemove,
      ui.hfBarClose,
      ui.pillToTable,
      ui.tblBarText,
      ui.tblBarRow,
      ui.tblBarCol,
      ui.tblBarHeader,
      ui.tblBarMerge,
      ui.tblBarSplit,
      ui.tblBarBg,
      ui.tblBarBorder,
      ui.tblBarDelete,
      ui.pasteKeep,
      ui.pastePlain,
      ui.pasteClose,
    ]) {
      b.addEventListener('mousedown', (e) => e.preventDefault())
    }
    ui.pillToTable.addEventListener('click', () => {
      tableBarAsText = false
      syncContextBars()
      editing?.focus()
    })
    ui.tblBarText.addEventListener('click', () => {
      tableBarAsText = true
      syncContextBars()
      editing?.focus()
    })
    ui.tblBarRow.addEventListener('click', () => {
      runById('row-below')
      editing?.focus()
    })
    ui.tblBarCol.addEventListener('click', () => {
      runById('col-right')
      editing?.focus()
    })
    ui.tblBarHeader.addEventListener('click', () => {
      runById('table-header-row')
      syncContextBars()
      editing?.focus()
    })
    ui.tblBarMerge.addEventListener('click', () => {
      runById('table-merge-right')
      syncContextBars()
      editing?.focus()
    })
    ui.tblBarSplit.addEventListener('click', () => {
      runById('table-split')
      syncContextBars()
      editing?.focus()
    })
    ui.tblBarBg.addEventListener('click', () => {
      const cmd = registry.get('table-bg')
      if (cmd) pal.open(undefined, cmd)
    })
    ui.tblBarBorder.addEventListener('click', () => {
      const cmd = registry.get('table-border')
      if (cmd) pal.open(undefined, cmd)
    })
    ui.tblBarDelete.addEventListener('click', () => {
      runById('delete-table')
      syncContextBars()
      editing?.focus()
    })

    // ------------------------------------------------------------- right-click context menu
    function closeContextMenu(): void {
      if (ui.ctxMenu.hidden) return
      ui.ctxMenu.hidden = true
      ui.ctxMenu.replaceChildren()
    }

    function openContextMenu(x: number, y: number, inTable: boolean): void {
      const ed = editing
      if (!ed || !current) return
      pill.closeMenu(false)
      closeNav()
      pct.close()
      const d = scope.document
      const items: HTMLElement[] = []
      const addItem = (
        label: string,
        onClick: () => void,
        opts?: { disabled?: boolean; danger?: boolean; shortcut?: string },
      ) => {
        const b = d.createElement('button')
        b.type = 'button'
        b.className = opts?.danger ? 'ctx-item is-danger' : 'ctx-item'
        b.setAttribute('role', 'menuitem')
        b.disabled = !!opts?.disabled
        b.append(label)
        if (opts?.shortcut) {
          const s = d.createElement('span')
          s.className = 'shortcut'
          s.textContent = opts.shortcut
          b.append(s)
        }
        b.addEventListener('mousedown', (e) => e.preventDefault())
        b.addEventListener('click', () => {
          closeContextMenu()
          onClick()
          ed.focus()
        })
        items.push(b)
      }
      const addSep = () => {
        const hr = d.createElement('div')
        hr.className = 'ctx-sep'
        hr.setAttribute('role', 'separator')
        items.push(hr)
      }

      const hasSel = !ed.collapsed()
      addItem('Cut', () => d.execCommand('cut'), { disabled: readOnly || !hasSel, shortcut: '⌘X' })
      addItem('Copy', () => d.execCommand('copy'), { disabled: !hasSel, shortcut: '⌘C' })
      if (!readOnly) {
        addSep()
        addItem('Format painter', () => runById('format-painter'))
        addItem('Clear formatting', () => runById('clear-formatting'))
        addItem('Update style to match', () => runById('update-style'))
        addSep()
        addItem('Paragraph…', () => para.open())
        addItem('Insert link…', () => links.open())
        addItem('Insert footnote', () => runById('footnote'))
        if (inTable) {
          addSep()
          addItem('Insert row below', () => runById('row-below'))
          addItem('Insert column right', () => runById('col-right'))
          addItem('Repeat header row', () => runById('table-header-row'))
          addItem('Merge cell right', () => runById('table-merge-right'))
          addItem('Split cell', () => runById('table-split'))
          addItem('Cell shading…', () => {
            const cmd = registry.get('table-bg')
            if (cmd) pal.open(undefined, cmd)
          })
          addItem('Table borders…', () => {
            const cmd = registry.get('table-border')
            if (cmd) pal.open(undefined, cmd)
          })
          addItem('Delete row', () => runById('delete-row'))
          addItem('Delete column', () => runById('delete-col'))
          addItem('Delete table', () => runById('delete-table'), { danger: true })
        }
      }

      ui.ctxMenu.replaceChildren(...items)
      ui.ctxMenu.hidden = false
      const rect = ui.ctxMenu.getBoundingClientRect()
      const left = Math.max(8, Math.min(x, scope.window.innerWidth - rect.width - 8))
      const top = Math.max(8, Math.min(y, scope.window.innerHeight - rect.height - 8))
      ui.ctxMenu.style.left = `${Math.round(left)}px`
      ui.ctxMenu.style.top = `${Math.round(top)}px`
    }
    ui.ctxMenu.addEventListener(
      'keydown',
      menuKeys(
        ui.ctxMenu,
        scope,
        (byEscape) => {
          closeContextMenu()
          if (byEscape) editing?.focus()
        },
        { horizontal: false },
      ),
    )

    // ------------------------------------------------------------- post-paste chip
    let lastPastePlain: string | null = null
    let cancelPasteChip: (() => void) | null = null

    function hidePasteChip(): void {
      cancelPasteChip?.()
      cancelPasteChip = null
      lastPastePlain = null
      ui.pasteChip.hidden = true
    }

    function showPasteChip(plainText: string): void {
      const ed = editing
      if (!ed || !plainText || readOnly) return
      lastPastePlain = plainText
      ui.pasteChip.hidden = false
      const r = ed.caretRect
      const w = ui.pasteChip.offsetWidth || 240
      const left = r
        ? Math.max(8, Math.min(r.left, scope.window.innerWidth - w - 12))
        : Math.max(8, scope.window.innerWidth / 2 - w / 2)
      const top = r ? Math.min(scope.window.innerHeight - 80, r.bottom + 8) : 96
      ui.pasteChip.style.left = `${Math.round(left)}px`
      ui.pasteChip.style.top = `${Math.round(top)}px`
      cancelPasteChip?.()
      cancelPasteChip = scope.timeout(() => hidePasteChip(), 8000)
    }

    ui.pasteKeep.addEventListener('click', () => {
      hidePasteChip()
      editing?.focus()
    })
    ui.pastePlain.addEventListener('click', () => {
      const text = lastPastePlain
      hidePasteChip()
      const ed = editing
      if (!ed || !text) return
      ed.undo()
      ed.typeText(text, performance.now())
      ed.focus()
    })
    ui.pasteClose.addEventListener('click', () => {
      hidePasteChip()
      editing?.focus()
    })
    ui.tocBarUpdate.addEventListener('click', () => {
      editing?.updateToc(performance.now())
      outlineZoom.syncOutlineFooter()
      syncContextBars()
      editing?.focus()
    })
    ui.tocBarConfig.addEventListener('click', () => tocDlg.open(true))
    ui.tocBarRemove.addEventListener('click', () => {
      editing?.removeToc(performance.now())
      outlineZoom.syncOutlineFooter()
      syncContextBars()
      editing?.focus()
    })
    ui.hfBarInsertImg.addEventListener('click', () => {
      ui.pictureInput.click()
    })
    ui.hfBarInsertPn.addEventListener('click', () => {
      editing?.pageField(false, performance.now())
      editing?.focus()
    })
    ui.hfBarPn.addEventListener('click', () => pageNumbers.open())
    ui.hfBarSwitch.addEventListener('click', () => {
      const kind = editing?.currentHfKind()
      editing?.openHeaderFooter(kind === 'footer' ? 'header' : 'footer')
      syncContextBars()
    })
    ui.hfBarRemove.addEventListener('click', () => {
      const kind = editing?.currentHfKind()
      if (kind) editing?.removeHeaderFooter(kind)
      syncContextBars()
      editing?.focus()
    })
    ui.hfBarClose.addEventListener('click', () => {
      editing?.leaveHeaderFooter()
      syncContextBars()
      editing?.focus()
    })
    const rotation = rotationDialog(scope, getEd, fallbackFocus)
    const captions = captionDialog(scope, getEd, fallbackFocus)
    const refs = refDialog(scope, getEd, fallbackFocus)
    const dates = dateDialog(scope, getEd, fallbackFocus)
    const chars = charDialog(scope, announce, getEd, fallbackFocus)
    fillShortcuts(scope.root)
    tooltips(scope)
    const focusRegion = regions(scope, {
      focusDocument() {
        if (!current || !editing) return false
        editing.focus()
        return true
      },
      closeMenus() {
        pill.closeMenu(false)
        closeNav()
        pct.close()
      },
    })
    $('skip').addEventListener('click', (e) => {
      e.preventDefault()
      focusRegion('document')
    })

    if (standalone) {
      await io.recent()
      await io.samples()
    }

    // ------------------------------------------------------------- collab & tab sync

    function collabContext(): EditorContext {
      return {
        session,
        doc: () => current,
        overlay,
        get readOnly() {
          return readOnly
        },
        setReadOnly: (on) => setReadOnly(on || (embed?.readOnly ?? false)),
        applyRemote: (out) => editing?.applyRemote(out),
        selection: () => ({
          anchor: editing?.anchor ?? [0, 0],
          head: editing?.head ?? [0, 0],
        }),
        select: (anchor, head = anchor, scrollTo = true) =>
          editing?.select(anchor, head, false, scrollTo),
        onSelectionChange(fn) {
          selectionSubs.add(fn)
          return () => selectionSubs.delete(fn)
        },
        onLocalUpdate(fn) {
          updateSubs.add(fn)
          return () => updateSubs.delete(fn)
        },
        onDispose: (fn) => disposers.push(fn),
        announce,
        setConnectionState: (s, t) => status.showConnection(s, t),
        root,
        scope,
      }
    }

    function stopSync(): void {
      for (const f of disposers.splice(0)) {
        try {
          f()
        } catch {
          // Ignore errors from dead/crashed core during teardown.
        }
      }
      try {
        tabs?.stop()
      } catch {
        // Ignore.
      }
      tabs = null
      try {
        collab?.stop()
      } catch {
        // Ignore.
      }
      collab = null
    }

    function startTabSync(): void {
      stopSync()
      if (!editing) return
      const q = new URLSearchParams(location.search)
      const url = import.meta.env.DEV ? q.get('collab') : null
      if (url) {
        void import('./collab').then(({ startCollab }) => {
          if (scope.isDisposed || destroyed) return
          collab = startCollab(collabContext(), {
            connect: async () => ({ url, readOnly: q.get('ro') === '1' }),
            user: { id: q.get('user') ?? 'u', name: q.get('name') ?? 'Me', color: '#1565c0' },
          })
          Object.assign(window, { skrivCollab: collab })
        })
        return
      }
      const opened = current
      void local.docKey().then((key) => {
        if (!key || current !== opened || tabs || scope.isDisposed || destroyed) return
        tabs = startTabs(collabContext(), key, {
          onSaved: () => local.baseChanged(),
          onShared: () => local.shared(),
        })
      })
    }

    // ------------------------------------------------------------- teardown & crash handling

    // Register each subsystem independently so a crash in one never skips the rest (P0-3).
    cleanups.push(() => {
      selectionSubs.clear()
      updateSubs.clear()
    })
    cleanups.push(() => stopSync())
    cleanups.push(() => flow?.dispose())
    cleanups.push(() => editing?.dispose())
    cleanups.push(() => current?.dispose())

    applyReadOnly()

    // Coalesce late font arrivals on the next animation frame (after `document.fonts.add` in `Fonts`).
    core.fonts.onRelayout = () => {
      if (io.openingCount > 0 || destroyed || core.guard.dead || cancelRelayout) return
      cancelRelayout = scope.frame(() => {
        cancelRelayout = null
        const doc = current
        if (!doc || !flow || destroyed || core.guard.dead) return
        doc.refreshAll()
        flow.build()
      })
    }

    core.guard.onCrash(() => {
      if (destroyed) return
      local.halt()
      clearDocTimers()
      const msg = local.safe()
        ? 'skriv stopped unexpectedly and can no longer edit. Reload the page: edits from the latest autosave will be restored from the browser.'
        : 'skriv stopped unexpectedly and can no longer edit. Reload the page.'
      io.onCrash(msg)
      status.showError(msg)
      announce(msg)
      readOnly = true
      applyReadOnly()
    })

    const onTrap = (e: unknown) => {
      if (standalone ? isOurTrap(e, ['']) : isOurTrap(e, ['skriv_wasm_bg', 'skriv_wasm.wasm']))
        core.guard.trap(e)
    }
    scope.on(scope.window, 'error', (ev) => onTrap(ev.error))
    scope.on(scope.window, 'unhandledrejection', (ev) => onTrap(ev.reason))

    if (embed) {
      const { file } = embed
      const stored = embed.docId ? await local.recover(file.bytes) : null
      if (destroyed) return { destroy, save: () => io.saveNow(), focus, setTheme, setReadOnly }
      const origin = embed.docId ? await sha256(file.bytes) : undefined
      if (destroyed) return { destroy, save: () => io.saveNow(), focus, setTheme, setReadOnly }
      const opened = await io.open(
        stored?.odt ?? file.bytes,
        file.name,
        null,
        stored ?? undefined,
        origin,
      )
      if (!opened) throw new Error(ui.error.textContent || 'skriv could not open the file')
      if (stored && io.restoredEdits) {
        status.note('Unsaved changes have been restored.')
        io.edited()
      }
      io.emitState(true)
      if (embed.collab && !destroyed) {
        const { startCollab }: { startCollab: StartCollab } = await import('./collab')
        if (!destroyed) collab = startCollab(collabContext(), embed.collab)
      }
    }

    return { destroy, save: () => io.saveNow(), focus, setTheme, setReadOnly }
  }
}
