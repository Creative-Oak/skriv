// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

// skriv in the browser: the editor, mountable into any element. Open an ODT
// or a DOCX, edit it, save it. Layout is skriv's own engine; the document
// lives in Loro; saving keeps every untouched part of the file byte for byte.
//
// Two ways to run it, one editor: the standalone app (`main.ts`: start
// screen, recent documents, files on disk, the browser's copy) and the
// embed (`packages/embed`: the host gives the file and takes the bytes
// back). Everything the editor does to the page goes through its `Scope`
// (`scope.ts`), so `destroy()` leaves nothing behind.

import { announcer, keysDialog, regions } from './a11y'
import { charDialog } from './chardialog'
import { blocksToHtml, htmlToBlocks } from './clipboard'
import type {
  CollabConfig,
  CollabHandle,
  ConnectionState,
  EditorContext,
  StartCollab,
} from './collab-api'
import {
  type Align,
  type Core,
  Doc,
  type Omissions,
  type Outcome,
  type PageImage,
  type Pos,
  start,
} from './core'
import { dateDialog } from './datedialog'
import { Editing, type TableOp } from './editing'
import { Find } from './find'
import { Flow } from './flow'
import {
  bytesIn,
  type Format,
  formatLabel,
  formatOf,
  mimeOf,
  nativeFormat,
  OPEN_TYPES,
  prepareFormat,
  stem,
  withExtension,
} from './formats'
import { PX, PX_100, pageAt, pageTop, setScale } from './geometry'
import { linkDialog } from './linkdialog'
import { Local, type LocalState } from './local'
import { mountMarkup } from './markup'
import { pageSetupDialog } from './pagesetup'
import { paragraphDialog } from './paragraph'
import { isPictureFile, MAX_PICTURE_BYTES, PICTURE_TYPES } from './pictures'
import * as print from './print'
import { Proofing } from './proofing'
import { LANGUAGE_CHOICES, languageLabel, ticked } from './proofing/language'
import { fromHost } from './proofing/personal'
import { renderRecent, renderResume, resumeCandidate } from './recent'
import { toBase64 } from './replica'
import { rotationDialog } from './rotdialog'
import { Scope } from './scope'
import { fillShortcuts, label as shortcutLabel } from './shortcuts'
import { type Stored, sha256 } from './store'
import { startTabs, type Tabs } from './tabs'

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
  dictionary?: {
    list(): Promise<string[]>
    add(w: string): Promise<void>
    remove(w: string): Promise<void>
  }
  collab?: CollabConfig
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

export async function createEditor(opts: EditorOptions): Promise<Editor> {
  const { assets, embed } = opts
  const standalone = !!opts.standalone
  const scope = new Scope(opts.root, { ...(standalone ? { prefix: '' } : {}), page: standalone })
  const root = opts.root
  mountMarkup(scope, embed?.theme ?? opts.theme)
  root.dataset.mode = embed ? 'embed' : 'standalone'
  const announce = announcer(scope)
  let readOnly = embed?.readOnly ?? false
  let destroyed = false
  /** Undone, newest first, by `destroy`. */
  const cleanups: (() => void)[] = []
  let coreRef: Core | null = null

  /**
   * Let go of everything: the document's pictures, the proofing worker, the
   * sync, every listener and timer, the browser copy (written one last time
   * first), the session's memory and the fonts put in the page; then the
   * root is emptied.
   */
  function destroy(): void {
    if (destroyed) return
    destroyed = true
    for (const f of cleanups.reverse()) {
      try {
        f()
      } catch {
        // What it undid is gone with the page.
      }
    }
    // The browser copy is written (from the session) while the scope is undone: the session goes after.
    scope.dispose()
    coreRef?.dispose()
    root.replaceChildren()
    root.classList.remove('skriv-root')
    for (const k of ['theme', 'mode', 'input', 'readonly', 'anchors']) delete root.dataset[k]
  }

  try {
    return await build()
  } catch (e) {
    destroy()
    throw e
  }

  // The rest is the editor. It is a function body (and not a module) so that
  // every editor has its own state, and so `destroy` can reach all of it.
  async function build(): Promise<Editor> {
    const $ = <T extends HTMLElement = HTMLElement>(id: string) => scope.$<T>(id)

    const ui = {
      title: $('title'),
      state: $('state'),
      stateText: $('state-text'),
      open: $<HTMLButtonElement>('open'),
      save: $<HTMLButtonElement>('save'),
      welcomeOpen: $<HTMLButtonElement>('welcome-open'),
      file: $<HTMLInputElement>('file'),
      undo: $<HTMLButtonElement>('undo'),
      redo: $<HTMLButtonElement>('redo'),
      zoomOut: $<HTMLButtonElement>('zoom-out'),
      zoomFit: $<HTMLButtonElement>('zoom-fit'),
      zoomIn: $<HTMLButtonElement>('zoom-in'),
      toggleOutline: $<HTMLButtonElement>('toggle-outline'),
      toggleAnchors: $<HTMLButtonElement>('toggle-anchors'),
      outline: $('outline'),
      outlineList: $('outline-list'),
      scroller: $('scroller'),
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
      mode: $('mode'),
      stOmitted: $<HTMLButtonElement>('st-omitted'),
      stFormat: $('st-format'),
      stProofing: $<HTMLButtonElement>('st-proofing'),
      stLang: $('st-lang'),
      omittedPanel: $('omitted-panel'),
      drop: $('drop'),
      pill: $('pill'),
      styleBtn: $<HTMLButtonElement>('style-btn'),
      styleName: $('style-name'),
      styleDirect: $('style-direct'),
      styleMenu: $('style-menu'),
      bold: $<HTMLButtonElement>('bold'),
      italic: $<HTMLButtonElement>('italic'),
      underline: $<HTMLButtonElement>('underline'),
      strike: $<HTMLButtonElement>('strike'),
      formatBtn: $<HTMLButtonElement>('format-btn'),
      formatMenu: $('format-menu'),
      fileBtn: $<HTMLButtonElement>('file-btn'),
      fileMenu: $('file-menu'),
      tableBtn: $<HTMLButtonElement>('table-btn'),
      tableMenu: $('table-menu'),
      insertBtn: $<HTMLButtonElement>('insert-btn'),
      insertMenu: $('insert-menu'),
      altEditor: $('alt-editor'),
      altText: $<HTMLTextAreaElement>('alt-text'),
      altSave: $<HTMLButtonElement>('alt-save'),
      altCancel: $<HTMLButtonElement>('alt-cancel'),
      picW: $<HTMLInputElement>('pic-w'),
      picH: $<HTMLInputElement>('pic-h'),
      picKeep: $<HTMLInputElement>('pic-keep'),
      pictureInput: $<HTMLInputElement>('picture-input'),
      bullets: $<HTMLButtonElement>('bullets'),
      numbers: $<HTMLButtonElement>('numbers'),
    }
    const pagesEl = ui.doc.querySelector('.pages') as HTMLElement
    const flowEl = ui.doc.querySelector('.flow') as HTMLElement
    const overlay = ui.doc.querySelector('.overlay') as HTMLElement
    const num = new Intl.NumberFormat('da-DK')

    // The File System Access API (Chrome, Edge): open a file and save back to it.
    interface FileHandle {
      name: string
      getFile(): Promise<File>
      createWritable(): Promise<{ write(data: Blob): Promise<void>; close(): Promise<void> }>
      queryPermission?(o: { mode: string }): Promise<string>
      requestPermission?(o: { mode: string }): Promise<string>
    }
    const fsa = window as unknown as {
      showOpenFilePicker?: (o: object) => Promise<FileHandle[]>
    }
    let current: Doc | null = null
    let flow: Flow | null = null
    let editing: Editing | null = null
    let fileName = 'dokument.odt'
    let handle: FileHandle | null = null
    /** When the browser copy was last announced (ms): see `showLocal`. */
    let localAnnouncedAt = -Infinity
    /** Zoom as a factor of 100 %; null fits the page to the window's width. */
    let zoom: number | null = null
    const ZOOMS = [0.5, 0.67, 0.75, 0.9, 1, 1.1, 1.25, 1.5, 1.75, 2]

    setViewControls(false)
    const core = await start(assets, opts.wasm, opts.docxWasm).catch((e: unknown) => {
      showError(`skriv kunne ikke starte: ${String(e)}`)
      throw e
    })
    coreRef = core
    const session = core.session
    // The browser copy of the documents (IndexedDB): autosave and the recent list.
    const local = await Local.create(
      session,
      { status: showLocal, note },
      {
        scope,
        // An embedded editor keeps a browser copy only where the host named the document.
        ...(embed ? { disabled: !embed.docId, ...(embed.docId ? { id: embed.docId } : {}) } : {}),
      },
    )

    // ------------------------------------------------------------- opening

    async function pick(): Promise<void> {
      if (!confirmDiscard()) return
      if (fsa.showOpenFilePicker) {
        try {
          const [h] = await fsa.showOpenFilePicker({ types: OPEN_TYPES, multiple: false })
          if (h) await openFile(await h.getFile(), h)
        } catch {
          // Cancelled.
        }
        return
      }
      ui.file.click()
    }

    ui.open.addEventListener('click', () => void pick())
    ui.welcomeOpen.addEventListener('click', () => void pick())
    ui.file.addEventListener('change', () => {
      const f = ui.file.files?.[0]
      if (f) void openFile(f, null)
      ui.file.value = ''
    })

    let dragDepth = 0
    const hasFiles = (e: DragEvent) => e.dataTransfer?.types.includes('Files') ?? false
    /** Only pictures are dragged over a document that is open: they go in, they don't replace it. */
    const draggingPictures = (e: DragEvent) => {
      const items = [...(e.dataTransfer?.items ?? [])]
      return (
        !!editing &&
        items.length > 0 &&
        items.every((i) => i.kind === 'file' && PICTURE_TYPES.includes(i.type))
      )
    }
    /** Whether a drag is ours: anywhere in the standalone app; pictures over an editable embed. */
    const ours = (e: DragEvent) =>
      hasFiles(e) && (standalone || (!readOnly && scope.owns(e) && draggingPictures(e)))
    scope.on(window, 'dragenter', (e) => {
      if (!ours(e)) return
      dragDepth++
      const label = ui.drop.firstElementChild
      if (label)
        label.textContent = draggingPictures(e)
          ? 'Slip billedet for at sætte det ind'
          : 'Slip filen for at åbne den'
      ui.drop.hidden = false
    })
    scope.on(window, 'dragleave', () => {
      dragDepth = Math.max(0, dragDepth - 1)
      if (dragDepth === 0) ui.drop.hidden = true
    })
    scope.on(window, 'dragover', (e) => {
      if (ours(e)) e.preventDefault()
    })
    scope.on(window, 'drop', (e) => {
      if (!ours(e)) return
      e.preventDefault()
      dragDepth = 0
      ui.drop.hidden = true
      // Pictures dropped on an open document go in where they are dropped.
      const dropped = [...(e.dataTransfer?.files ?? [])]
      if (!readOnly && editing && current && dropped.length > 0 && dropped.every(isPictureFile)) {
        void insertPictureFiles(dropped, editing.posAt(e))
        return
      }
      // An embedded editor has its document from the host: a dropped file is not opened.
      if (!standalone) return
      const item = e.dataTransfer?.items[0] as
        | (DataTransferItem & { getAsFileSystemHandle?: () => Promise<FileHandle | null> })
        | undefined
      const f = e.dataTransfer?.files[0]
      if (!f || !confirmDiscard()) return
      const h = item?.getAsFileSystemHandle?.()
      if (h) void h.then((fh) => openFile(f, fh)).catch(() => openFile(f, null))
      else void openFile(f, null)
    })

    async function openFile(f: File, h: FileHandle | null): Promise<void> {
      if (!formatOf(f.name)) {
        showError(
          `«${f.name}» er hverken en .odt- eller en .docx-fil. skriv åbner ODF-tekst og Word-dokumenter.`,
        )
        return
      }
      await open(new Uint8Array(await f.arrayBuffer()), f.name, h)
    }

    /**
     * Open a document: `bytes` is the ODT. A document restored from the browser
     * copy (`restored`) also brings the snapshot with the edits the file lacks.
     */
    async function open(
      bytes: Uint8Array,
      name: string,
      h: FileHandle | null = null,
      restored?: Stored,
      origin?: string,
    ): Promise<boolean> {
      // Whatever the previous document has pending goes to the browser copy
      // before the session is given another.
      local.flush()
      let doc: Doc
      try {
        doc = await Doc.open(core, bytes, restored?.snapshot ?? undefined)
        doc.readOnly = readOnly
      } catch (e) {
        const why = explain(e instanceof Error ? e.message : String(e))
        showError(
          restored
            ? `Kunne ikke gendanne «${name}» med ændringerne: ${why} Dem ligger stadig i browseren.`
            : `Kunne ikke åbne «${name}»: ${why}`,
        )
        return false
      }
      const previous = current
      current = doc
      fileName = name
      handle = h
      ui.error.hidden = true
      ui.welcome.hidden = true
      ui.doc.hidden = false
      ui.save.hidden = false
      ui.pill.hidden = false
      ui.formatBtn.disabled = false
      closeMenu(false)
      closeFormat(false)
      closeTable(false)
      closeFile(false)
      closeInsert(false)
      closeAltEditor(false)
      ui.tableBtn.disabled = false
      ui.insertBtn.disabled = false
      const title = doc.summary.title ?? stem(name)
      ui.title.textContent = title
      if (standalone) document.title = `${title} — skriv`
      setViewControls(true)
      caretPage = -1
      caretRegion = ''
      caretFlag = ''
      ui.stFormat.textContent = formatLabel(nativeFormat(session, name))
      showOmissions(doc.summary.omitted)
      updateWords()
      buildOutline()
      setScale(scaleNow())
      if (!flow) flow = new Flow(doc, ui.doc, pagesEl, flowEl)
      flow.reset(doc)
      showZoom()
      ui.scroller.scrollTop = 0
      if (!editing) editing = new Editing(host(), doc, flow)
      editing.reset(doc, flow)
      ui.stProofing.hidden = readOnly
      proofing.open(doc, editing)
      find.attach(doc, editing)
      previous?.dispose()
      // For measuring and debugging in development builds only.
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
            print: printStats,
            clipboard: { htmlToBlocks, blocksToHtml },
          },
        })
      // An embedded editor leaves focus to the host (`focus()` on the handle).
      if (standalone) editing.focus()
      local.begin({ name, title, odt: bytes, handle: h, restored, ...(origin ? { origin } : {}) })
      if (standalone) startTabSync()
      if (!embed) setSaved(!session.edited())
      updateUndo()
      onScroll()
      // The page is up: now the faces it did not need, then the dictionaries.
      core.fonts.startBackground()
      return true
    }

    /** The start screen's "Fortsæt med …" and "Seneste dokumenter", from the browser copy. */
    async function recent(): Promise<void> {
      const metas = await local.list()
      renderResume(ui.resume, ui.resumeBtn, ui.resumeText, resumeCandidate(metas))
      renderRecent(ui.recent, ui.recentList, metas, {
        open: (id) => void restore(id),
        remove: (id) => void forget(id),
      })
    }

    ui.resumeBtn.addEventListener('click', () => {
      if (ui.resumeBtn.dataset.id) void restore(ui.resumeBtn.dataset.id)
    })

    /** Open a document from the browser copy: its ODT, and the edits the file doesn't have. */
    async function restore(id: string): Promise<void> {
      const stored = await local.load(id)
      if (!stored) {
        note('Dokumentet findes ikke længere i browseren.')
        await recent()
        return
      }
      await open(
        stored.odt,
        stored.meta.name,
        (stored.meta.handle as FileHandle | undefined) ?? null,
        stored,
      )
    }

    /** Take a document off the list; with edits the file doesn't have, only after asking. */
    async function forget(id: string): Promise<void> {
      const m = (await local.list()).find((x) => x.id === id)
      if (
        m?.unsaved &&
        !confirm(
          `«${m.name}» har ændringer, der ikke er gemt i filen. Fjerner du den fra listen, går de tabt. Fjern alligevel?`,
        )
      )
        return
      await local.remove(id)
      await recent()
    }

    /** Samples from the generated corpus, and `?doc=` for a same-origin path. */
    async function samples(): Promise<void> {
      try {
        const list: string[] = await (await fetch(`${assets}samples/index.json`)).json()
        ui.samples.replaceChildren(
          ...list.map((f) => {
            const li = document.createElement('li')
            const a = document.createElement('a')
            a.href = `?doc=samples/${encodeURIComponent(f)}`
            a.textContent = f.replace(/\.odt$/, '').replaceAll('-', ' ')
            li.append(a)
            return li
          }),
        )
      } catch {
        ui.samples.parentElement?.querySelector('h3')?.remove()
      }
      const doc = new URLSearchParams(location.search).get('doc')
      if (!doc) return
      const url = new URL(doc, location.href)
      if (url.origin !== location.origin) return
      const r = await fetch(url)
      if (!r.ok) {
        showError(`Kunne ikke hente «${doc}» (${r.status}).`)
        return
      }
      await open(
        new Uint8Array(await r.arrayBuffer()),
        decodeURIComponent(url.pathname.split('/').pop() ?? doc),
      )
    }

    /** The core's errors, in words a person can act on. */
    function explain(msg: string): string {
      if (msg.includes('encrypted'))
        return 'filen er beskyttet med en adgangskode, og det kan skriv ikke åbne endnu.'
      if (msg.includes('not a text document'))
        return 'filen er ikke et tekstdokument (måske et regneark, en præsentation eller en tegning).'
      if (msg.includes('Zip') || msg.includes('zip'))
        return 'filen ser ikke ud til at være en gyldig .odt-fil (den kan være beskadiget).'
      return msg
    }

    function showError(msg: string): void {
      ui.error.textContent = msg
      ui.error.hidden = false
    }

    // ------------------------------------------------------------- editing

    const REFUSALS: Record<string, string> = {
      'read-only': 'Du kan kun læse dette dokument.',
      "the document changed since; the earlier steps can't be undone":
        'Andre har ændret dokumentet, så de ældre trin kan ikke fortrydes.',
      "lists in tables can't be made here yet": 'Lister i tabeller kan ikke laves endnu.',
      "the first item can't go a level in": 'Det første punkt i en liste kan ikke rykkes ind.',
      "this part of the document can't be edited yet":
        'Den her del af dokumentet kan ikke redigeres endnu.',
      "a selection that leaves or enters a table can't be deleted yet":
        'En markering ind i eller ud af en tabel kan ikke slettes endnu.',
      "a selection across a table can't be deleted yet":
        'En markering hen over en tabel kan ikke slettes endnu.',
      'not in a table': 'Markøren står ikke i en tabel.',
      unsupported:
        'Filen er ikke et billede, skriv kan indsætte. Brug PNG, JPEG, GIF, WebP eller SVG.',
      'too-large': 'Billedet er for stort. Billeder må højst fylde 20 MB.',
      'no such picture': 'Billedet findes ikke mere.',
      'the table has merged cells here':
        'Tabellen har sammenlagte celler her, så det kan ikke lade sig gøre endnu.',
      "the last row can't be deleted": 'Den sidste række kan ikke slettes.',
      "the last column can't be deleted": 'Den sidste kolonne kan ikke slettes.',
      'a table needs 1 to 200 rows and 1 to 26 columns':
        'En tabel skal have 1 til 200 rækker og 1 til 26 kolonner.',
    }

    let noteTimer = 0
    function note(msg: string): void {
      ui.stNote.textContent = msg
      announce(msg)
      clearTimeout(noteTimer)
      noteTimer = setTimeout(() => {
        ui.stNote.textContent = ''
      }, 5000) as unknown as number
    }

    // ------------------------------------------------------------- proofing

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
      note,
      // The dictionaries wait for the page and the rest of the fonts.
      after: core.fonts.background,
    })

    function showProofing(): void {
      const on = proofing.on
      ui.stProofing.setAttribute('aria-pressed', `${on}`)
      ui.stProofing.textContent = !on
        ? 'Stavekontrol: fra'
        : proofing.state === 'failed'
          ? 'Stavekontrol: ikke tilgængelig'
          : proofing.state === 'loading'
            ? 'Stavekontrol: henter ordbøger…'
            : 'Stavekontrol: dansk og engelsk'
    }
    ui.stProofing.addEventListener('click', () => {
      proofing.setEnabled(!proofing.on)
      showProofing()
      editing?.focus()
    })
    ui.stProofing.addEventListener('mousedown', (e) => e.preventDefault())
    ui.scroller.addEventListener('scroll', () => proofing.schedule(120), { passive: true })
    ui.scroller.addEventListener('scroll', () => find.schedule(), { passive: true })
    showProofing()

    // ------------------------------------------------------------- find and replace

    const find = new Find({
      scope,
      announce,
      get readOnly() {
        return readOnly
      },
      overlay,
      scroller: ui.scroller,
      docEl: ui.doc,
      note,
      // The bar moved the scroller: where the caret is on screen changed.
      layout() {
        editing?.measure()
        editing?.draw(false)
        proofing.schedule(0)
      },
    })

    const selectionSubs = new Set<() => void>()
    const updateSubs = new Set<() => void>()
    let wordsTimer = 0
    /** When the document last changed (spelling is not announced while typing). */
    let lastEdit = 0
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
        changed(out: Outcome, touched: Set<string>) {
          lastEdit = performance.now()
          if (embed) edited()
          else setSaved(false)
          local.edited()
          for (const f of [...updateSubs]) f()
          updateUndo()
          const doc = current
          if (!doc) return
          proofing.onEdit(touched, out.caret)
          find.onEdit()
          // Headings: the outline follows their text.
          const p = doc.paras[out.caret[0]]
          if (out.structural || p?.h) {
            doc.outline = JSON.parse(doc.s.outline())
            buildOutline()
          }
          clearTimeout(wordsTimer)
          wordsTimer = setTimeout(() => {
            doc.readSummary()
            updateWords()
            onScroll()
          }, 400) as unknown as number
        },
        fonts: core.fonts,
        refused(why: string) {
          const msg = REFUSALS[why]
          if (msg) note(msg)
        },
        save: () => void save(),
        selection: () => {
          schedulePill()
          for (const f of [...selectionSubs]) f()
        },
        announce,
        insertLink: () => links.open(),
        pictures: (files: File[], at: Pos | null) => void insertPictureFiles(files, at),
        rotation: (deg: number) => rotation.open(deg),
      }
    }

    // ------------------------------------------------------------- typography pill

    /** Danish names for direct formatting, as the pill's note shows them. */
    const PROPS: Record<string, string> = {
      'font-weight': 'fed',
      'font-style': 'kursiv',
      'font-size': 'skriftstørrelse',
      'font-name': 'skrifttype',
      'font-family': 'skrifttype',
      color: 'farve',
      'background-color': 'baggrund',
      'text-underline-style': 'understregning',
      'text-underline-width': 'understregning',
      'text-underline-color': 'understregning',
      'text-line-through-style': 'gennemstregning',
      'text-line-through-type': 'gennemstregning',
      'text-align': 'justering',
      'margin-left': 'indrykning',
      'margin-right': 'indrykning',
      'text-indent': 'indrykning af første linje',
      'margin-top': 'afstand over',
      'margin-bottom': 'afstand under',
      'line-height': 'linjeafstand',
      'break-before': 'sideskift',
      'keep-with-next': 'hold sammen med næste',
    }
    const propName = (p: string) => PROPS[p] ?? p

    let pillFrame = 0
    function schedulePill(): void {
      if (pillFrame) return
      pillFrame = requestAnimationFrame(() => {
        pillFrame = 0
        if (!scope.isDisposed) updatePill()
      })
    }

    function updatePill(): void {
      if (!current || !editing) return
      const st = current.paraStyle(editing.head[0])
      ui.styleName.textContent = st?.display || 'Ingen typografi'
      const direct = [...new Set((st?.direct ?? []).map(propName))]
      ui.styleDirect.hidden = direct.length === 0
      ui.styleDirect.textContent = `+${direct.length}`
      ui.styleBtn.setAttribute(
        'aria-label',
        `Typografi: ${st?.display || 'ingen'}${direct.length ? `, direkte formatering: ${direct.join(', ')}` : ''}`,
      )
      const s = editing.state()
      ui.bold.setAttribute('aria-pressed', `${s.bold}`)
      ui.italic.setAttribute('aria-pressed', `${s.italic}`)
      ui.underline.setAttribute('aria-pressed', `${s.underline}`)
      ui.strike.setAttribute('aria-pressed', `${s.strike}`)
      ui.stLang.hidden = false
      ui.stLang.textContent = languageLabel(editing.language())
      const list = current.listKind(editing.head[0])
      ui.bullets.setAttribute('aria-pressed', `${list === 'bullet'}`)
      ui.numbers.setAttribute('aria-pressed', `${list === 'number'}`)
      announceCaret(current, editing)
    }

    /** The page the caret was on, and the misspelled word it is in: -1 and '' when none or not yet known. */
    let caretPage = -1
    let caretFlag = ''
    /** The note the caret is in (`citing.k`), or '' in the body. */
    let caretRegion = ''
    let flagAnnouncedAt = 0

    /**
     * What a sighted person sees without being told: a new page under the
     * caret, a word with a wavy line. Said once when it changes, never per
     * keystroke (the word being typed is left alone, as the squiggle is).
     */
    function announceCaret(doc: Doc, ed: Editing): void {
      // Into a note, out of it: said once, as the page is.
      const n = doc.noteOf(ed.head[0])
      const region = n ? `${n.note[0]}.${n.note[1]}` : ''
      if (region !== caretRegion) {
        if (n) announce(`${n.endnote ? 'Slutnote' : 'Fodnote'} ${n.label}`.trim())
        else if (caretRegion) announce('Tilbage i teksten')
        caretRegion = region
      }
      const c = doc.s.locate(ed.head[0], ed.head[1])
      const page = c.length >= 5 ? (c[0] as number) : -1
      if (page >= 0 && page !== caretPage) {
        if (caretPage >= 0)
          announce(`Side ${num.format(page + 1)} af ${num.format(doc.pages.length)}`)
        caretPage = page
      }
      const now = performance.now()
      const flag = ed.collapsed() && now - lastEdit > 1500 ? proofing.flaggedAt(ed.head) : ''
      if (flag && flag !== caretFlag && now - flagAnnouncedAt > 1500) {
        flagAnnouncedAt = now
        announce(flag.startsWith('grammar') ? 'Grammatikfejl' : 'Stavefejl')
      }
      caretFlag = flag
    }

    // The pill's buttons act on the document without taking focus from it.
    for (const b of [
      ui.bold,
      ui.italic,
      ui.underline,
      ui.strike,
      ui.bullets,
      ui.numbers,
      ui.styleBtn,
      ui.formatBtn,
      ui.tableBtn,
      ui.insertBtn,
    ])
      b.addEventListener('mousedown', (e) => e.preventDefault())
    ui.bold.addEventListener('click', () => editing?.toggle('bold', performance.now()))
    ui.italic.addEventListener('click', () => editing?.toggle('italic', performance.now()))
    ui.underline.addEventListener('click', () => editing?.toggle('underline', performance.now()))
    ui.strike.addEventListener('click', () => editing?.toggle('strike', performance.now()))
    ui.bullets.addEventListener('click', () => editing?.toggleList(false, performance.now()))
    ui.numbers.addEventListener('click', () => editing?.toggleList(true, performance.now()))

    ui.styleBtn.addEventListener('click', () => {
      if (ui.styleMenu.hidden) openMenu()
      else closeMenu(true)
    })

    function openMenu(): void {
      if (!current || !editing) return
      closeFile(false)
      closeInsert(false)
      closeFormat(false)
      closeTable(false)
      const st = current.paraStyle(editing.head[0])
      const items: HTMLElement[] = []
      const direct = [...new Set((st?.direct ?? []).map(propName))]
      if (direct.length) {
        const note = document.createElement('div')
        note.className = 'menu-note'
        note.textContent = `${st?.display || 'Afsnittet'} med direkte formatering: ${direct.join(', ')}.`
        items.push(note)
      }
      for (const s of current.styles()) {
        const b = document.createElement('button')
        b.type = 'button'
        b.setAttribute('role', 'menuitemradio')
        b.setAttribute('aria-checked', `${s.name === st?.name}`)
        const label = document.createElement('span')
        label.textContent = s.display
        b.append(label)
        if (s.level) {
          const lvl = document.createElement('span')
          lvl.className = 'lvl'
          lvl.textContent = `Niveau ${s.level}`
          b.append(lvl)
        }
        b.addEventListener('click', () => {
          closeMenu(false)
          editing?.setStyle(s.name, performance.now())
          editing?.focus()
        })
        items.push(b)
      }
      ui.styleMenu.replaceChildren(...items)
      lock(ui.styleMenu)
      ui.styleMenu.hidden = false
      ui.styleBtn.setAttribute('aria-expanded', 'true')
      const checked = ui.styleMenu.querySelector<HTMLElement>(
        '[aria-checked="true"]:not(:disabled)',
      )
      const first = ui.styleMenu.querySelector<HTMLElement>('button:not(:disabled)')
      ;(checked ?? first ?? ui.styleBtn).focus()
      checked?.scrollIntoView({ block: 'nearest' })
    }

    function closeMenu(refocus: boolean): void {
      if (ui.styleMenu.hidden) return
      ui.styleMenu.hidden = true
      ui.styleBtn.setAttribute('aria-expanded', 'false')
      if (refocus) ui.styleBtn.focus()
    }

    ui.styleMenu.addEventListener('keydown', (e) => {
      const buttons = [...ui.styleMenu.querySelectorAll<HTMLElement>('button:not(:disabled)')]
      const i = buttons.indexOf(document.activeElement as HTMLElement)
      if (e.key === 'ArrowDown' || e.key === 'ArrowUp') {
        e.preventDefault()
        const n = buttons.length
        buttons[(i + (e.key === 'ArrowDown' ? 1 : n - 1) + n) % n]?.focus()
      } else if (e.key === 'Home' || e.key === 'End') {
        e.preventDefault()
        buttons[e.key === 'Home' ? 0 : buttons.length - 1]?.focus()
      } else if (e.key === 'Escape') {
        e.preventDefault()
        closeMenu(false)
        editing?.focus()
      } else if (e.key === 'Tab') {
        closeMenu(false)
      }
    })
    scope.on(window, 'pointerdown', (e) => {
      if (!ui.pill.contains(e.target as Node)) closeMenu(false)
      if (!ui.formatBtn.parentElement?.contains(e.target as Node)) closeFormat(false)
      if (!ui.tableBtn.parentElement?.contains(e.target as Node)) closeTable(false)
      if (!ui.insertBtn.parentElement?.contains(e.target as Node)) closeInsert(false)
    })

    // ------------------------------------------------------------- Formatér menu

    const SIZES = [9, 10, 11, 12, 14, 16, 18, 24, 28, 36]
    /** Dark enough for 4.5:1 or better on white. */
    const COLOURS: [string, string][] = [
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
    const BACKGROUNDS: [string, string][] = [
      ['Gul', '#fff176'],
      ['Grøn', '#c5e8b7'],
      ['Blå', '#bfdcf5'],
      ['Lyserød', '#f8c8dc'],
      ['Grå', '#dde1e6'],
    ]
    /** The families skriv can draw; other fonts in a file show as the nearest of these. */
    const FONTS: [string, string][] = [
      ['Liberation Serif', 'Med fødder (serif)'],
      ['Liberation Sans', 'Uden fødder (sans)'],
    ]
    const ALIGNS: [Align, string][] = [
      ['start', 'Venstre'],
      ['center', 'Centreret'],
      ['end', 'Højre'],
      ['justify', 'Lige margener'],
    ]
    /** Line spacing in the Formatér menu: more (exact, at least) is in the Afsnit dialog. */
    const LINE_SPACINGS: [string, number][] = [
      ['Enkelt', 100],
      ['1,15', 115],
      ['1,5', 150],
      ['Dobbelt', 200],
    ]
    const CHEVRON =
      '<svg class="chev" aria-hidden="true" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.6" stroke-linecap="round" stroke-linejoin="round"><path d="M9 6l6 6-6 6"></path></svg>'
    const TICK =
      '<svg class="tick" aria-hidden="true" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="3" stroke-linecap="round" stroke-linejoin="round"><path d="M5 12.5l4.5 4.5L19 7.5"></path></svg>'

    ui.formatBtn.addEventListener('click', () => {
      if (ui.formatMenu.hidden) openFormat()
      else closeFormat(true)
    })

    function openFormat(): void {
      if (!editing) return
      closeFile(false)
      closeInsert(false)
      closeMenu(false)
      closeTable(false)
      const s = editing.state()
      const ed = editing
      const apply = (f: () => void) => () => {
        closeFormat(false)
        f()
        ed.focus()
      }
      const item = (checked: boolean, cls: string, click: () => void) => {
        const b = document.createElement('button')
        b.type = 'button'
        b.className = cls
        b.setAttribute('role', 'menuitemradio')
        b.setAttribute('aria-checked', `${checked}`)
        b.addEventListener('click', apply(click))
        return b
      }
      const group = (name: string, id: string, items: HTMLElement[], row = false) => {
        const g = document.createElement('div')
        g.className = 'group'
        g.setAttribute('role', 'group')
        g.setAttribute('aria-labelledby', scope.id(id))
        const h = document.createElement('div')
        h.className = 'heading'
        h.id = scope.id(id)
        h.textContent = name
        const box = document.createElement('div')
        if (row) box.className = 'items'
        box.append(...items)
        g.append(h, box)
        return g
      }

      const sizes = SIZES.map((n) => {
        const b = item(s.direct_size && !s.mixed_size && s.size === n, 'size', () =>
          ed.setValue('size', n, performance.now()),
        )
        b.append(`${n}`)
        b.setAttribute('aria-label', `${n} punkt`)
        return b
      })
      const asStyle = item(!s.direct_size, '', () => ed.setValue('size', null, performance.now()))
      asStyle.append('Som typografien')
      asStyle.insertAdjacentHTML('beforeend', TICK)

      const colours = [
        ['Automatisk', null] as [string, string | null],
        ...COLOURS.map(([n, c]) => [n, c] as [string, string | null]),
      ].map(([name, c]) => {
        const on = c === null ? !s.direct_color : s.direct_color && !s.mixed_color && s.color === c
        const b = item(on, '', () => ed.setValue('color', c, performance.now()))
        const sw = document.createElement('span')
        sw.className = c === null ? 'swatch auto' : 'swatch'
        if (c) sw.style.setProperty('--c', c)
        sw.setAttribute('aria-hidden', 'true')
        b.append(sw, name)
        b.insertAdjacentHTML('beforeend', TICK)
        return b
      })

      const fontAsStyle = item(!s.direct_font, '', () =>
        ed.setValue('font', null, performance.now()),
      )
      fontAsStyle.append('Som typografien')
      fontAsStyle.insertAdjacentHTML('beforeend', TICK)
      const fonts = FONTS.map(([family, hint]) => {
        const b = item(s.direct_font && !s.mixed_font && s.font === family, '', () =>
          ed.setValue('font', family, performance.now()),
        )
        const name = document.createElement('span')
        name.className = 'font-name'
        name.style.fontFamily = `"${family}"`
        name.textContent = family
        b.append(name)
        b.setAttribute('aria-label', `${family}, ${hint.toLowerCase()}`)
        b.insertAdjacentHTML('beforeend', TICK)
        return b
      })

      const backgrounds = [
        ['Ingen', null] as [string, string | null],
        ...BACKGROUNDS.map(([n, c]) => [n, c] as [string, string | null]),
      ].map(([name, c]) => {
        const on =
          c === null
            ? !s.direct_background && !s.background
            : !s.mixed_background && s.background === c
        const b = item(on, 'size highlight', () => ed.setValue('background', c, performance.now()))
        const sw = document.createElement('span')
        sw.className = c === null ? 'swatch none' : 'swatch'
        if (c) sw.style.setProperty('--c', c)
        sw.setAttribute('aria-hidden', 'true')
        b.append(sw)
        b.setAttribute('aria-label', c === null ? 'Ingen baggrund' : `${name} baggrund`)
        b.title = name
        return b
      })

      const aligns = ALIGNS.map(([a, name]) => {
        const b = item(s.align === a, '', () => ed.align(a, performance.now()))
        b.append(name)
        b.insertAdjacentHTML('beforeend', TICK)
        return b
      })

      // Raised and lowered text: on and off, each its own choice.
      const check = (label: string, on: boolean, click: () => void) => {
        const b = document.createElement('button')
        b.type = 'button'
        b.setAttribute('role', 'menuitemcheckbox')
        b.setAttribute('aria-checked', `${on}`)
        b.addEventListener('click', apply(click))
        b.append(label)
        b.insertAdjacentHTML('beforeend', TICK)
        return b
      }
      const scripts = [
        check('Hævet skrift', s.superscript, () => ed.toggle('superscript', performance.now())),
        check('Sænket skrift', s.subscript, () => ed.toggle('subscript', performance.now())),
      ]

      // Paragraph layout: a line spacing submenu, indents, space before and after.
      const pv = ed.paraValues()
      const action = (label: string, click: () => void) => {
        const b = document.createElement('button')
        b.type = 'button'
        b.setAttribute('role', 'menuitem')
        b.textContent = label
        b.addEventListener('click', apply(click))
        return b
      }
      const lineBtn = document.createElement('button')
      lineBtn.type = 'button'
      lineBtn.id = scope.id('fmt-line-btn')
      lineBtn.setAttribute('role', 'menuitem')
      lineBtn.setAttribute('aria-haspopup', 'menu')
      lineBtn.setAttribute('aria-expanded', 'false')
      lineBtn.setAttribute('aria-controls', scope.id('fmt-line-menu'))
      lineBtn.append('Linjeafstand')
      lineBtn.insertAdjacentHTML('beforeend', CHEVRON)
      const lineMenu = document.createElement('div')
      lineMenu.id = scope.id('fmt-line-menu')
      lineMenu.className = 'sub'
      lineMenu.setAttribute('role', 'menu')
      lineMenu.setAttribute('aria-label', 'Linjeafstand')
      lineMenu.hidden = true
      for (const [name, value] of LINE_SPACINGS) {
        const on = pv?.line_kind === 'percent' && Math.abs(pv.line_value - value) < 0.5
        const b = item(on, '', () => ed.lineSpacing({ kind: 'percent', value }, performance.now()))
        b.setAttribute('role', 'menuitemradio')
        b.append(name)
        b.insertAdjacentHTML('beforeend', TICK)
        lineMenu.append(b)
      }
      lineBtn.addEventListener('click', () => {
        const open = lineMenu.hidden
        lineMenu.hidden = !open
        lineBtn.setAttribute('aria-expanded', `${open}`)
        if (open)
          (
            lineMenu.querySelector<HTMLElement>('[aria-checked="true"]') ??
            lineMenu.querySelector<HTMLElement>('button')
          )?.focus()
      })
      const layout = [
        lineBtn,
        lineMenu,
        action('Forøg indrykning', () => ed.indentBy(true, performance.now())),
        action('Formindsk indrykning', () => ed.indentBy(false, performance.now())),
        action(`${pv && pv.before > 0 ? 'Fjern' : 'Tilføj'} afstand før afsnit`, () =>
          ed.spaceAround(true, performance.now()),
        ),
        action(`${pv && pv.after > 0 ? 'Fjern' : 'Tilføj'} afstand efter afsnit`, () =>
          ed.spaceAround(false, performance.now()),
        ),
        action('Afsnit…', () => para.open()),
      ]
      const page = [action('Sideopsætning…', () => pageSetup.open())]

      const lang = ed.language()
      const languages = LANGUAGE_CHOICES.map(([choice, name]) => {
        const b = item(ticked(lang, choice), '', () => ed.setLanguage(choice, performance.now()))
        b.append(name)
        b.insertAdjacentHTML('beforeend', TICK)
        return b
      })
      const dictionary = document.createElement('button')
      dictionary.type = 'button'
      dictionary.dataset.always = ''
      dictionary.setAttribute('role', 'menuitem')
      dictionary.textContent = 'Personlig ordbog…'
      dictionary.addEventListener('click', () => {
        closeFormat(false)
        proofing.openDictionary(() => ed.focus())
      })

      ui.formatMenu.replaceChildren(
        group('Skrifttype', 'fmt-font', [fontAsStyle, ...fonts]),
        group('Skriftstørrelse', 'fmt-size', [...sizes, asStyle], true),
        group('Farve', 'fmt-color', colours),
        group('Baggrund', 'fmt-background', backgrounds, true),
        group('Skrift', 'fmt-script', scripts),
        group('Justering', 'fmt-align', aligns),
        group('Afsnit', 'fmt-para', layout),
        group('Sprog', 'fmt-lang', [...languages, dictionary]),
        group('Side', 'fmt-page', page),
      )
      lock(ui.formatMenu)
      ui.formatMenu.hidden = false
      ui.formatBtn.setAttribute('aria-expanded', 'true')
      const checked = ui.formatMenu.querySelector<HTMLElement>(
        '[aria-checked="true"]:not(:disabled)',
      )
      const first = ui.formatMenu.querySelector<HTMLElement>('button:not(:disabled)')
      ;(checked ?? first ?? ui.formatBtn).focus()
    }

    function closeFormat(refocus: boolean): void {
      if (ui.formatMenu.hidden) return
      ui.formatMenu.hidden = true
      ui.formatBtn.setAttribute('aria-expanded', 'false')
      if (refocus) ui.formatBtn.focus()
    }

    ui.formatMenu.addEventListener('keydown', (e) => {
      // What is shown: the line spacing submenu is out of reach while it is closed.
      const buttons = [
        ...ui.formatMenu.querySelectorAll<HTMLElement>('button:not(:disabled)'),
      ].filter((b) => !b.closest('[hidden]'))
      const here = document.activeElement as HTMLElement | null
      const i = buttons.indexOf(here as HTMLElement)
      const n = buttons.length
      // The submenu: Right opens it, Left goes back to its button.
      if (e.key === 'ArrowRight' && here?.getAttribute('aria-haspopup') === 'menu') {
        e.preventDefault()
        if (here.getAttribute('aria-expanded') === 'false') here.click()
        return
      }
      const sub = here?.closest<HTMLElement>('.sub')
      if (e.key === 'ArrowLeft' && sub) {
        e.preventDefault()
        sub.hidden = true
        const owner = ui.formatMenu.querySelector<HTMLElement>(`[aria-controls="${sub.id}"]`)
        owner?.setAttribute('aria-expanded', 'false')
        owner?.focus()
        return
      }
      const next = e.key === 'ArrowDown' || e.key === 'ArrowRight'
      if (next || e.key === 'ArrowUp' || e.key === 'ArrowLeft') {
        e.preventDefault()
        buttons[(i + (next ? 1 : n - 1) + n) % n]?.focus()
      } else if (e.key === 'Home' || e.key === 'End') {
        e.preventDefault()
        buttons[e.key === 'Home' ? 0 : n - 1]?.focus()
      } else if (e.key === 'Escape') {
        e.preventDefault()
        closeFormat(false)
        editing?.focus()
      } else if (e.key === 'Tab') {
        closeFormat(false)
      }
    })

    // ------------------------------------------------------------- Tabel menu

    const TABLE_ITEMS: [op: TableOp, label: string, needsTable: boolean][] = [
      ['insert', 'Indsæt tabel', false],
      ['row-above', 'Indsæt række over', true],
      ['row-below', 'Indsæt række under', true],
      ['delete-row', 'Slet række', true],
      ['col-left', 'Indsæt kolonne til venstre', true],
      ['col-right', 'Indsæt kolonne til højre', true],
      ['delete-col', 'Slet kolonne', true],
    ]

    ui.tableBtn.addEventListener('mousedown', (e) => e.preventDefault())
    ui.tableBtn.addEventListener('click', () => {
      if (ui.tableMenu.hidden) openTable()
      else closeTable(true)
    })

    function openTable(): void {
      if (!editing || !current) return
      closeFile(false)
      closeInsert(false)
      closeMenu(false)
      closeFormat(false)
      const ed = editing
      const inTable = current.inTable(ed.head[0])
      ui.tableMenu.replaceChildren(
        ...TABLE_ITEMS.map(([op, label, needsTable]) => {
          const b = document.createElement('button')
          b.type = 'button'
          b.setAttribute('role', 'menuitem')
          b.dataset.op = op
          b.textContent = label
          b.disabled = needsTable && !inTable
          b.addEventListener('click', () => {
            closeTable(false)
            ed.tableEdit(op, performance.now())
            ed.focus()
          })
          return b
        }),
      )
      lock(ui.tableMenu)
      ui.tableMenu.hidden = false
      ui.tableBtn.setAttribute('aria-expanded', 'true')
      ;(ui.tableMenu.querySelector<HTMLElement>('button:not(:disabled)') ?? ui.tableBtn).focus()
    }

    function closeTable(refocus: boolean): void {
      if (ui.tableMenu.hidden) return
      ui.tableMenu.hidden = true
      ui.tableBtn.setAttribute('aria-expanded', 'false')
      if (refocus) ui.tableBtn.focus()
    }

    ui.tableMenu.addEventListener('keydown', (e) => {
      const buttons = [...ui.tableMenu.querySelectorAll<HTMLElement>('button:not(:disabled)')]
      const i = buttons.indexOf(document.activeElement as HTMLElement)
      const n = buttons.length
      const next = e.key === 'ArrowDown' || e.key === 'ArrowRight'
      if (next || e.key === 'ArrowUp' || e.key === 'ArrowLeft') {
        e.preventDefault()
        buttons[(i + (next ? 1 : n - 1) + n) % n]?.focus()
      } else if (e.key === 'Home' || e.key === 'End') {
        e.preventDefault()
        buttons[e.key === 'Home' ? 0 : n - 1]?.focus()
      } else if (e.key === 'Escape') {
        e.preventDefault()
        closeTable(false)
        editing?.focus()
      } else if (e.key === 'Tab') {
        closeTable(false)
      }
    })

    // ------------------------------------------------------------- Filer menu and printing

    const FILE_ITEMS: [id: string, label: string, needsDoc: boolean][] = embed
      ? [
          // The host has the file: no opening, and saving is delivering it. Downloads are copies.
          ['save', 'Gem', true],
          ['docx', 'Hent som Word-dokument (.docx)', true],
          ['odt', 'Hent som ODT (.odt)', true],
          ['versions', 'Versionshistorik…', true],
          ['print', 'Udskriv…', true],
          ['pdf', 'Gem som PDF…', true],
          ['keys', 'Tastaturgenveje', false],
        ]
      : [
          ['open', 'Åbn…', false],
          ['save', 'Gem', true],
          ['docx', 'Gem som Word-dokument (.docx)', true],
          ['odt', 'Gem som ODT', true],
          ['versions', 'Versionshistorik…', true],
          ['print', 'Udskriv…', true],
          ['pdf', 'Gem som PDF…', true],
          ['keys', 'Tastaturgenveje', false],
        ]

    /** What the last print preparation did (for measuring; also on `window.skriv` in development). */
    const printStats = { pages: 0, sizes: [] as [number, number][], ms: 0, prints: 0 }

    ui.fileBtn.addEventListener('mousedown', (e) => e.preventDefault())
    ui.fileBtn.addEventListener('click', () => {
      if (ui.fileMenu.hidden) openFileMenu()
      else closeFile(true)
    })

    function openFileMenu(): void {
      closeInsert(false)
      closeMenu(false)
      closeFormat(false)
      closeTable(false)
      ui.fileMenu.replaceChildren(
        ...FILE_ITEMS.filter(([id]) => id !== 'versions' || collab?.openVersions).map(
          ([id, label, needsDoc]) => {
            const b = document.createElement('button')
            b.type = 'button'
            b.setAttribute('role', 'menuitem')
            b.dataset.op = id
            b.textContent = label
            b.disabled = (needsDoc && !current) || (id === 'save' && readOnly)
            b.addEventListener('click', () => {
              closeFile(false)
              if (id === 'keys') {
                keys.open()
                return
              }
              if (id === 'versions') collab?.openVersions?.()
              else if (id === 'open') void pick()
              else if (id === 'save') void save()
              else if (id === 'docx' || id === 'odt') void saveAs(id)
              else void printDocument(id === 'pdf')
              if (id !== 'open') editing?.focus()
            })
            return b
          },
        ),
      )
      ui.fileMenu.hidden = false
      ui.fileBtn.setAttribute('aria-expanded', 'true')
      ui.fileMenu.querySelector<HTMLElement>('button:not(:disabled)')?.focus()
    }

    function closeFile(refocus: boolean): void {
      if (ui.fileMenu.hidden) return
      ui.fileMenu.hidden = true
      ui.fileBtn.setAttribute('aria-expanded', 'false')
      if (refocus) ui.fileBtn.focus()
    }

    ui.fileMenu.addEventListener('keydown', (e) => {
      const buttons = [...ui.fileMenu.querySelectorAll<HTMLElement>('button:not(:disabled)')]
      const i = buttons.indexOf(document.activeElement as HTMLElement)
      const n = buttons.length
      const next = e.key === 'ArrowDown' || e.key === 'ArrowRight'
      if (next || e.key === 'ArrowUp' || e.key === 'ArrowLeft') {
        e.preventDefault()
        buttons[(i + (next ? 1 : n - 1) + n) % n]?.focus()
      } else if (e.key === 'Home' || e.key === 'End') {
        e.preventDefault()
        buttons[e.key === 'Home' ? 0 : n - 1]?.focus()
      } else if (e.key === 'Escape') {
        e.preventDefault()
        closeFile(true)
      } else if (e.key === 'Tab') {
        closeFile(false)
      }
    })
    scope.on(document, 'mousedown', (e) => {
      if (!ui.fileMenu.hidden && !ui.fileMenu.parentElement?.contains(e.target as Node))
        closeFile(false)
    })

    /** Build the print container and keep what it cost. */
    function preparePrint(doc: Doc): print.Prepared {
      // Date and time fields show the time of printing.
      doc.refreshFields()
      const p = print.prepare(scope, doc)
      Object.assign(printStats, { pages: p.pages, sizes: p.sizes, ms: p.ms })
      return p
    }

    /**
     * Print, or "save as PDF" (the same dialog: a page can't choose the PDF
     * destination, so the status row says where to). The print container is
     * built here, with the pictures decoded, and `beforeprint` finds it ready.
     */
    async function printDocument(pdf: boolean): Promise<void> {
      if (!current) return
      if (pdf) note('Vælg «Gem som PDF» som printer i udskriftsdialogen.')
      const p = preparePrint(current)
      await print.imagesReady(p.root)
      window.print()
    }

    // The browser's own File → Print goes through here too: the container is
    // built if it isn't already; it is taken away again afterwards.
    scope.on(window, 'beforeprint', () => {
      if (!current) return
      if (!print.isPrepared(scope)) preparePrint(current)
      printStats.prints++
    })
    scope.on(window, 'afterprint', () => print.dispose(scope))
    cleanups.push(() => print.dispose(scope))
    scope.on(
      window,
      'keydown',
      (e) => {
        if ((e.ctrlKey || e.metaKey) && !e.altKey && !e.shiftKey && e.key.toLowerCase() === 'p') {
          if (!current || !scope.owns(e)) return
          e.preventDefault()
          void printDocument(false)
        }
      },
      true,
    )

    // ------------------------------------------------------------- Indsæt menu

    type InsertOp =
      | 'link'
      | 'date'
      | 'chars'
      | 'toc'
      | 'toc-update'
      | 'footnote'
      | 'page-break'
      | 'page-number'
      | 'page-count'
      | 'endnote'
      | 'go-note'
      | 'picture'
      | 'alt-text'
      | 'pic-size'

    /**
     * The menu's items. "Gå til noten" goes from a citation to its note's text;
     * with the caret in a note it says "Tilbage til teksten" and goes back to
     * just after the citation.
     */
    const INSERT_ITEMS: [op: InsertOp, label: string][] = [
      ['link', 'Link…'],
      ['date', 'Dato og klokkeslæt…'],
      ['chars', 'Specialtegn…'],
      ['toc', 'Indholdsfortegnelse'],
      ['toc-update', 'Opdater indholdsfortegnelse'],
      ['footnote', 'Fodnote'],
      ['endnote', 'Slutnote'],
      ['page-break', 'Sideskift'],
      ['page-number', 'Sidetal'],
      ['page-count', 'Antal sider'],
      ['go-note', 'Gå til noten'],
      ['picture', 'Billede…'],
      ['alt-text', 'Alternativ tekst…'],
      ['pic-size', 'Billedstørrelse…'],
    ]

    ui.insertBtn.addEventListener('click', () => {
      if (ui.insertMenu.hidden) openInsert()
      else closeInsert(true)
    })

    function openInsert(): void {
      if (!editing || !current) return
      closeFile(false)
      closeMenu(false)
      closeFormat(false)
      closeTable(false)
      const ed = editing
      const doc = current
      const inNote = doc.noteOf(ed.head[0])
      const inHf = ed.inHeaderFooter()
      const cited = ed.citedNote()
      ui.insertMenu.replaceChildren(
        ...INSERT_ITEMS.map(([op, label]) => {
          const b = document.createElement('button')
          b.type = 'button'
          b.setAttribute('role', 'menuitem')
          b.dataset.op = op
          b.textContent = op === 'go-note' && inNote ? 'Tilbage til teksten' : label
          if (op === 'link') {
            const k = document.createElement('span')
            k.className = 'shortcut'
            k.textContent = shortcutLabel('link')
            b.append(k)
          }
          b.disabled =
            ((op === 'link' || op === 'date' || op === 'chars' || op === 'toc') &&
              !ed.canEditHere()) ||
            (op === 'toc' && (!!inNote || inHf)) ||
            (op === 'toc-update' && (readOnly || !doc.hasToc())) ||
            (op === 'go-note' && !inNote && !cited) ||
            ((op === 'alt-text' || op === 'pic-size') && !ed.selectedPicture()) ||
            // A note can't hold a note.
            ((op === 'footnote' || op === 'endnote') && (!!inNote || inHf)) ||
            // A page break goes between paragraphs of the body, not in a table, a note, a header or a footer.
            (op === 'page-break' && (!!inNote || inHf || doc.inTable(ed.head[0]))) ||
            // Only a header or footer is drawn per page; in the body the field would show a stale number.
            ((op === 'page-number' || op === 'page-count') && !inHf)
          if ((op === 'page-number' || op === 'page-count') && !inHf)
            b.title =
              'Kun i sidehoved eller sidefod: i selve teksten kan sidetallet ikke vises rigtigt'
          b.addEventListener('click', () => {
            closeInsert(false)
            if (op === 'link') {
              links.open()
              return
            }
            if (op === 'date') {
              dates.open()
              return
            }
            if (op === 'chars') {
              chars.open()
              return
            }
            if (op === 'toc' || op === 'toc-update') {
              if (op === 'toc') ed.insertToc(performance.now())
              else ed.updateToc(performance.now())
              ed.focus()
              return
            }
            if (op === 'page-break') {
              ed.pageBreak(performance.now())
              ed.focus()
              return
            }
            if (op === 'page-number' || op === 'page-count') {
              ed.pageField(op === 'page-count', performance.now())
              ed.focus()
              return
            }
            if (op === 'go-note') {
              if (inNote) ed.backToCitation()
              else if (cited) ed.goToNote(cited)
              return
            }
            if (op === 'picture') {
              ui.pictureInput.click()
              return
            }
            if (op === 'alt-text' || op === 'pic-size') {
              openAltEditor(op === 'pic-size')
              return
            }
            // The caret goes into the new, empty note: its text is typed there.
            ed.insertNote(op === 'endnote', performance.now())
            ed.focus()
          })
          return b
        }),
      )
      lock(ui.insertMenu)
      ui.insertMenu.hidden = false
      ui.insertBtn.setAttribute('aria-expanded', 'true')
      ;(ui.insertMenu.querySelector<HTMLElement>('button:not(:disabled)') ?? ui.insertBtn).focus()
    }

    function closeInsert(refocus: boolean): void {
      if (ui.insertMenu.hidden) return
      ui.insertMenu.hidden = true
      ui.insertBtn.setAttribute('aria-expanded', 'false')
      if (refocus) ui.insertBtn.focus()
    }

    ui.insertMenu.addEventListener('keydown', (e) => {
      const buttons = [...ui.insertMenu.querySelectorAll<HTMLElement>('button:not(:disabled)')]
      const i = buttons.indexOf(document.activeElement as HTMLElement)
      const n = buttons.length
      const next = e.key === 'ArrowDown' || e.key === 'ArrowRight'
      if (next || e.key === 'ArrowUp' || e.key === 'ArrowLeft') {
        e.preventDefault()
        buttons[(i + (next ? 1 : n - 1) + n) % n]?.focus()
      } else if (e.key === 'Home' || e.key === 'End') {
        e.preventDefault()
        buttons[e.key === 'Home' ? 0 : n - 1]?.focus()
      } else if (e.key === 'Escape') {
        e.preventDefault()
        closeInsert(false)
        editing?.focus()
      } else if (e.key === 'Tab') {
        closeInsert(false)
      }
    })

    // ------------------------------------------------------------- pictures

    ui.pictureInput.addEventListener('change', () => {
      const files = [...(ui.pictureInput.files ?? [])]
      ui.pictureInput.value = ''
      void insertPictureFiles(files, null)
    })

    /**
     * Put image files in at `at` (the caret when none): each in turn, one undo
     * step each. Files that are not pictures, or are over the limit, are said
     * no to in the status row. The last picture is selected, and its alternative
     * text asked for.
     */
    async function insertPictureFiles(files: File[], at: Pos | null): Promise<void> {
      const ed = editing
      if (!ed || !current || readOnly) return
      let place = at
      let last: PageImage | null = null
      for (const f of files) {
        if (f.size > MAX_PICTURE_BYTES) {
          note(`«${f.name}» er for stort. Billeder må højst fylde 20 MB.`)
          continue
        }
        if (!isPictureFile(f)) {
          note(
            `«${f.name}» er ikke et billede, skriv kan indsætte. Brug PNG, JPEG, GIF, WebP eller SVG.`,
          )
          continue
        }
        const bytes = new Uint8Array(await f.arrayBuffer())
        if (editing !== ed) return
        const pic = ed.insertPicture(bytes, place, performance.now())
        place = null
        if (pic) last = pic
      }
      if (last) openAltEditor()
      else ed.focus()
    }

    /** The alternative text and the size of the selected picture are edited here. */
    let altTarget: PageImage | null = null

    const CM = 72 / 2.54
    /** Points as centimetres, as the size fields show them. */
    const cm = (pt: number) => `${Math.round((pt / CM) * 100) / 100}`

    function openAltEditor(size = false): void {
      const pic = editing?.selectedPicture()
      if (!pic || readOnly) return
      closeFile(false)
      closeMenu(false)
      closeFormat(false)
      closeTable(false)
      closeInsert(false)
      altTarget = pic.im
      ui.altText.value = pic.im.alt
      ui.picW.value = cm(pic.im.w)
      ui.picH.value = cm(pic.im.h)
      ui.picKeep.checked = true
      ui.altEditor.hidden = false
      if (size) {
        ui.picW.focus()
        ui.picW.select()
      } else {
        ui.altText.focus()
        ui.altText.setSelectionRange(ui.altText.value.length, ui.altText.value.length)
      }
    }

    // With "Bevar forholdet", one field follows the other.
    for (const [from, to] of [
      [ui.picW, ui.picH],
      [ui.picH, ui.picW],
    ] as const) {
      from.addEventListener('input', () => {
        const t = altTarget
        const v = Number(from.value)
        if (!t || !ui.picKeep.checked || !(v > 0)) return
        const ratio = from === ui.picW ? t.h / t.w : t.w / t.h
        to.value = `${Math.round(v * ratio * 100) / 100}`
      })
      from.addEventListener('keydown', (e) => {
        if (e.key === 'Enter') {
          e.preventDefault()
          saveAlt()
        } else if (e.key === 'Escape') {
          e.preventDefault()
          closeAltEditor(true)
        }
      })
    }

    function closeAltEditor(refocus: boolean): void {
      if (ui.altEditor.hidden) return
      ui.altEditor.hidden = true
      altTarget = null
      if (refocus) editing?.focus()
    }

    function saveAlt(): void {
      const t = altTarget
      if (!t || !editing) return
      // A size that changed (0.1 to 100 cm) is one undo step, the text another.
      const w = Number(ui.picW.value)
      const h = Number(ui.picH.value)
      const ok = (v: number) => v >= 0.1 && v <= 100
      if (!ok(w) || !ok(h)) {
        announce('Størrelsen skal være mellem 0,1 og 100 cm')
        ;(ok(w) ? ui.picH : ui.picW).focus()
        return
      }
      if (ui.picW.value !== cm(t.w) || ui.picH.value !== cm(t.h))
        editing.resizePicture(t, w * CM, h * CM, performance.now())
      if (ui.altText.value !== t.alt) editing.setPictureAlt(t, ui.altText.value, performance.now())
      closeAltEditor(true)
    }

    ui.altSave.addEventListener('click', saveAlt)
    ui.altCancel.addEventListener('click', () => closeAltEditor(true))
    ui.altText.addEventListener('keydown', (e) => {
      if (e.key === 'Escape') {
        e.preventDefault()
        closeAltEditor(true)
      } else if (e.key === 'Enter' && (e.ctrlKey || e.metaKey)) {
        e.preventDefault()
        saveAlt()
      }
    })

    ui.undo.addEventListener('click', () => {
      editing?.undo()
      editing?.focus()
    })
    ui.redo.addEventListener('click', () => {
      editing?.redo()
      editing?.focus()
    })

    function updateUndo(): void {
      ui.undo.disabled = readOnly || !session.can_undo()
      ui.redo.disabled = readOnly || !session.can_redo()
    }

    // ------------------------------------------------------------- read-only

    /** In a read-only document the menus are there, with what changes the document switched off. */
    function lock(menu: HTMLElement): void {
      if (!readOnly) return
      for (const b of menu.querySelectorAll<HTMLButtonElement>('button')) {
        if ('always' in b.dataset) continue
        b.disabled = true
        b.setAttribute('aria-disabled', 'true')
      }
    }

    /**
     * Bring everything in step with `readOnly`: the document refuses edits, the
     * surface takes no text, the pill and undo are off, the status row says so.
     */
    function applyReadOnly(): void {
      if (readOnly) root.dataset.readonly = ''
      else delete root.dataset.readonly
      for (const b of [
        ui.bold,
        ui.italic,
        ui.underline,
        ui.strike,
        ui.bullets,
        ui.numbers,
        ui.styleBtn,
      ])
        b.disabled = readOnly
      ui.stMode.hidden = !readOnly
      const label = [...ui.mode.childNodes].reverse().find((n) => n.nodeType === Node.TEXT_NODE)
      if (label) label.textContent = readOnly ? ' Skrivebeskyttet ' : ' Redigerer '
      closeMenu(false)
      closeFormat(false)
      closeTable(false)
      closeFile(false)
      closeInsert(false)
      closeAltEditor(false)
      if (current) current.readOnly = readOnly
      editing?.setReadOnly()
      proofing.disabledChanged()
      ui.stProofing.hidden = readOnly || !current
      showProofing()
      updateUndo()
    }

    function setReadOnly(on: boolean): void {
      if (on === readOnly || destroyed) return
      readOnly = on
      applyReadOnly()
    }

    function updateWords(): void {
      if (current) ui.stWords.textContent = `${num.format(current.summary.words)} ord`
    }

    /**
     * "Gemt" / "Ikke gemt" mean saved to the file. Whether the work is safe in
     * the browser meanwhile is told in the tooltip and the status row.
     */
    function setSaved(saved: boolean, text?: string): void {
      ui.state.hidden = false
      if (saved) ui.state.dataset.saved = ''
      else delete ui.state.dataset.saved
      ui.stateText.textContent = text ?? (saved ? 'Gemt' : 'Ikke gemt')
      showLocal(local.state)
    }

    function showLocal(s: LocalState): void {
      const saved = ui.state.dataset.saved !== undefined
      const failed = !saved && (s === 'failed' || s === 'off')
      const stored = !saved && s === 'stored'
      const text = stored ? 'Gemt i browseren' : failed ? 'Ikke gemt i browseren' : ''
      // Said when it changes; the autosave that follows every pause in typing
      // only once in a while.
      if (text !== ui.stLocal.textContent && text) {
        const now = performance.now()
        if (failed || now - localAnnouncedAt > 20_000) {
          localAnnouncedAt = now
          announce(text)
        }
      }
      ui.stLocal.textContent = text
      if (failed) ui.stLocal.dataset.failed = ''
      else delete ui.stLocal.dataset.failed
      ui.state.title = saved
        ? 'Gemt i filen'
        : failed
          ? 'Ikke gemt i filen, og kan ikke gemmes i browseren. Gem filen (Ctrl+S) for ikke at miste noget.'
          : 'Ikke gemt i filen. Dine ændringer gemmes i browseren, så de overlever en genindlæsning.'
    }

    /** Leaving or opening another document loses nothing while the browser keeps the edits. */
    function confirmDiscard(): boolean {
      return (
        !session.edited() ||
        local.safe() ||
        confirm('Dokumentet har ændringer, der ikke er gemt. Fortsæt alligevel?')
      )
    }

    scope.on(window, 'beforeunload', (e) => {
      // The embed: what the host has not been given. The standalone app: what the browser copy is not keeping.
      if (embed ? dirty() && !(embed.docId && local.safe()) : session.edited() && !local.safe())
        e.preventDefault()
    })

    // ------------------------------------------------------------- saving

    ui.save.addEventListener('click', () => void save())

    // ------------------------------------------------------------- the embed: delivering to the host

    /** Quiet this long after the last edit, and the autosave goes to the host. */
    const AUTOSAVE_MS = 3000
    /** After a failed save, the next attempt by itself. */
    const RETRY_MS = 10_000

    /** Counts every edit; a save is of the count it started at, so edits made while it ran stay unsaved. */
    let editSeq = 0
    let savedSeq = 0
    let saving = false
    let saveError: string | null = null
    let autosaveTimer = 0
    let inflight: Promise<void> | null = null
    let shownState = ''
    /** The sync's session id, once a collab has one: saves of everyone in it make one version. */
    let collab: CollabHandle | null = null
    let tabs: Tabs | null = null
    const disposers: (() => void)[] = []

    const dirty = () => editSeq !== savedSeq

    /** Tell the host, and the status row, when the state changed. */
    function emitState(silent = false): void {
      if (!embed) return
      const state = { dirty: dirty(), saving, error: saveError }
      const key = JSON.stringify(state)
      if (key === shownState) return
      shownState = key
      const text = saving ? 'Gemmer…' : saveError ? 'Ikke gemt' : dirty() ? 'Ikke gemt' : 'Gemt'
      ui.stSave.hidden = false
      ui.stSave.textContent = text
      ui.stSave.title = saveError ?? ''
      if (saveError) ui.stSave.dataset.failed = ''
      else delete ui.stSave.dataset.failed
      // The bar's own state, for the standalone look of the same row.
      ui.state.hidden = false
      if (!dirty() && !saving && !saveError) ui.state.dataset.saved = ''
      else delete ui.state.dataset.saved
      ui.stateText.textContent = text
      if (silent) return
      try {
        embed.onStateChange?.(state)
      } catch {
        // The host's callback is the host's.
      }
    }

    function scheduleAutosave(ms: number): void {
      clearTimeout(autosaveTimer)
      autosaveTimer = setTimeout(() => {
        if (scope.isDisposed || readOnly) return
        // Not in the middle of a composition (an IME is still choosing).
        if (editing?.composing) return scheduleAutosave(1000)
        void deliver().catch(() => undefined)
      }, ms) as unknown as number
    }

    /** The document changed (here, or in the sync): unsaved, and saved by itself when typing pauses. */
    function edited(): void {
      editSeq++
      emitState()
      if (!readOnly) scheduleAutosave(AUTOSAVE_MS)
    }

    /**
     * Give the file to the host (`options.save`). One save at a time: a request
     * while one runs waits for it and then saves what changed since. Nothing to
     * save: nothing is sent. Rejects when the host's `save` did (the state says
     * "Ikke gemt"; the next edit, Ctrl+S or the retry tries again).
     */
    async function deliver(): Promise<void> {
      if (!embed || !current || readOnly) return
      while (inflight) await inflight.catch(() => undefined)
      if (!dirty() || destroyed) return
      const seq = editSeq
      const fmt = embed.file.format
      const run = (async () => {
        clearTimeout(autosaveTimer)
        saving = true
        saveError = null
        emitState()
        let sent = false
        try {
          await prepareFormat(fmt)
          const { odt, out } = bytesIn(session, fmt)
          // The core took these bytes as its baseline (or not): the browser copy goes on from them
          // whether or not the host takes the file.
          local.rebase(odt, session.rebased())
          const id = collab?.sessionId?.()
          // The version vector of the document these bytes are, next to the session: a host can
          // tell exactly what a save covered.
          const info = id ? { session: id, version: toBase64(session.sync_version()) } : undefined
          sent = true
          await embed.save(out, fmt, info)
          savedSeq = seq
          local.delivered(await sha256(out))
        } catch (e) {
          saveError = (e instanceof Error && e.message) || 'Kunne ikke gemme'
          if (sent) local.undelivered()
          scheduleAutosave(RETRY_MS)
          throw e
        } finally {
          saving = false
          emitState()
        }
      })()
      inflight = run.then(
        () => {
          inflight = null
        },
        () => {
          inflight = null
        },
      )
      await run
      // Edits made while it ran: saved after the usual pause.
      if (dirty() && !saveError && !readOnly) scheduleAutosave(AUTOSAVE_MS)
    }

    async function saveNow(): Promise<void> {
      if (embed) return deliver()
      return save()
    }

    function focus(): void {
      if (current && editing) editing.focus()
      else ui.fileBtn.focus()
    }

    function setTheme(theme: 'light' | 'dark'): void {
      root.dataset.theme = theme
    }

    /**
     * Save: back to the opened file where the browser allows it (Chrome,
     * Edge), otherwise as a download.
     */
    async function save(): Promise<void> {
      if (!current) return
      if (embed) return deliver().catch(() => undefined)
      const fmt = nativeFormat(session, fileName)
      let odt: Uint8Array
      let bytes: Uint8Array
      try {
        await prepareFormat(fmt)
        ;({ odt, out: bytes } = bytesIn(session, fmt))
      } catch (e) {
        note(`Kunne ikke gemme: ${e instanceof Error ? e.message : String(e)}`)
        return
      }
      const blob = new Blob([bytes as BlobPart], { type: mimeOf(fmt) })
      if (handle) {
        try {
          // A handle restored from the browser copy needs the person's yes
          // again: asked here, when saving, and not when opening.
          if (handle.requestPermission) {
            const mode = { mode: 'readwrite' }
            const p = (await handle.queryPermission?.(mode)) ?? 'prompt'
            if (p !== 'granted' && (await handle.requestPermission(mode)) !== 'granted')
              throw new Error('permission')
          }
          setSaved(false, 'Gemmer…')
          const w = await handle.createWritable()
          await w.write(blob)
          await w.close()
          setSaved(true)
          announce('Gemt')
          local.saved(odt, handle, session.rebased())
          tabs?.saved()
          return
        } catch {
          // Fall through to a download.
        }
      }
      download(blob, withExtension(fileName, fmt))
      setSaved(true, 'Gemt som download')
      announce('Gemt som download')
      local.saved(odt, null, session.rebased())
      tabs?.saved()
    }

    function download(blob: Blob, name: string): void {
      const a = document.createElement('a')
      a.href = URL.createObjectURL(blob)
      a.download = name
      a.click()
      setTimeout(() => URL.revokeObjectURL(a.href), 10_000)
    }

    /**
     * "Gem som Word-dokument" and "Gem som ODT": a copy in the other format,
     * downloaded. The open file and its saved state stay as they are.
     */
    async function saveAs(fmt: Format): Promise<void> {
      if (!current) return
      try {
        await prepareFormat(fmt)
        const { odt, out } = bytesIn(session, fmt)
        // That was a save as far as the core is concerned: the browser copy goes on from its bytes.
        local.rebase(odt, session.rebased())
        download(new Blob([out as BlobPart], { type: mimeOf(fmt) }), withExtension(fileName, fmt))
        note(`Gemt som ${formatLabel(fmt)} (en kopi; den åbne fil er uændret).`)
      } catch (e) {
        note(`Kunne ikke gemme: ${e instanceof Error ? e.message : String(e)}`)
      }
    }

    // ------------------------------------------------------------- layout and zoom

    function scaleNow(): number {
      if (!current) return PX_100
      if (zoom !== null) return zoom * PX_100
      const style = getComputedStyle(ui.scroller)
      const avail =
        ui.scroller.clientWidth - parseFloat(style.paddingLeft) - parseFloat(style.paddingRight)
      return Math.min(PX_100, avail / Math.max(1, ...current.sizes.map(([w]) => w)))
    }

    function showZoom(): void {
      ui.zoomFit.textContent = `${Math.round((PX / PX_100) * 100)} %`
      ui.zoomFit.setAttribute(
        'aria-label',
        zoom === null
          ? 'Zoom: tilpasset bredden'
          : `Zoom ${Math.round(zoom * 100)} %. Tilpas til bredden`,
      )
    }

    /** Re-render at a new scale, keeping the same spot of the document in view. */
    function rezoom(z: number | null): void {
      if (!current || !flow) return
      const before = ui.scroller.scrollTop / Math.max(1, ui.doc.offsetHeight)
      zoom = z
      setScale(scaleNow())
      flow.build()
      showZoom()
      ui.scroller.scrollTop = before * ui.doc.offsetHeight
      editing?.measure()
      editing?.draw(false)
      proofing.refresh()
      find.refresh()
      onScroll()
      placeOutline()
    }

    ui.zoomIn.addEventListener('click', () => {
      const now = PX / PX_100
      rezoom(ZOOMS.find((z) => z > now + 0.01) ?? (ZOOMS[ZOOMS.length - 1] as number))
    })
    ui.zoomOut.addEventListener('click', () => {
      const now = PX / PX_100
      rezoom([...ZOOMS].reverse().find((z) => z < now - 0.01) ?? (ZOOMS[0] as number))
    })
    ui.zoomFit.addEventListener('click', () => rezoom(null))

    let resizeTimer = 0
    scope.on(window, 'resize', () => {
      if (zoom !== null) return
      clearTimeout(resizeTimer)
      resizeTimer = setTimeout(() => rezoom(null), 120) as unknown as number
    })

    function setViewControls(on: boolean): void {
      for (const b of [ui.zoomIn, ui.zoomOut, ui.zoomFit, ui.toggleOutline, ui.toggleAnchors])
        b.disabled = !on
    }

    // ------------------------------------------------------------- anchors

    // "Vis ankre": the chips of floating pictures, on screen only (on by default).
    ui.toggleAnchors.addEventListener('click', () => {
      const on = ui.toggleAnchors.getAttribute('aria-pressed') !== 'true'
      ui.toggleAnchors.setAttribute('aria-pressed', `${on}`)
      if (on) delete ui.doc.dataset.anchors
      else ui.doc.dataset.anchors = 'off'
    })

    // ------------------------------------------------------------- outline

    ui.toggleOutline.addEventListener('click', () => {
      const on = ui.toggleOutline.getAttribute('aria-pressed') !== 'true'
      ui.toggleOutline.setAttribute('aria-pressed', `${on}`)
      ui.outline.hidden = !on
      placeOutline()
    })

    /**
     * The outline floats over the canvas without taking room from the page. It
     * sits bare on the grey where the page leaves at least its width free at
     * the left; otherwise (a narrow window, a big zoom) it gets a card
     * background and overlays the page's left edge.
     */
    function placeOutline(): void {
      if (ui.outline.hidden) return
      const free = ui.doc.getBoundingClientRect().left - ui.scroller.getBoundingClientRect().left
      ui.outline.classList.toggle('over', free < ui.outline.offsetWidth + 24)
    }

    function buildOutline(): void {
      const doc = current
      if (!doc) return
      ui.outline.hidden = ui.toggleOutline.getAttribute('aria-pressed') !== 'true'
      placeOutline()
      if (doc.outline.length === 0) {
        const li = document.createElement('li')
        li.className = 'empty'
        li.textContent = 'Ingen overskrifter'
        ui.outlineList.replaceChildren(li)
        return
      }
      ui.outlineList.replaceChildren(
        ...doc.outline.map((h) => {
          const li = document.createElement('li')
          const a = document.createElement('a')
          a.href = '#'
          a.dataset.id = h.id
          a.style.paddingLeft = `${12 + (Math.min(h.level, 6) - 1) * 14}px`
          const n = document.createElement('span')
          n.className = 'num'
          n.textContent = h.label ?? ''
          n.hidden = !h.label
          const t = document.createElement('span')
          t.className = 'label'
          t.textContent = h.text
          a.title = h.text
          a.append(n, t)
          a.addEventListener('click', (e) => {
            e.preventDefault()
            goTo(h.id)
          })
          li.append(a)
          return li
        }),
      )
      onScroll()
    }

    /** Scroll to a heading and put the caret at its start. */
    function goTo(id: string): void {
      const doc = current
      const flat = doc?.flatOf.get(id)
      if (!doc || flat === undefined) return
      const at = doc.where(flat)
      if (!at) return
      ui.scroller.scrollTop = ui.doc.offsetTop + pageTop(at.page) + at.y * PX - 16
      editing?.measure()
      editing?.select([flat, 0], [flat, 0], false, false)
      editing?.focus()
    }

    // ------------------------------------------------------------- status

    ui.scroller.addEventListener(
      'scroll',
      () => requestAnimationFrame(() => !scope.isDisposed && onScroll()),
      {
        passive: true,
      },
    )

    function onScroll(): void {
      const doc = current
      if (!doc) return
      const probe = ui.scroller.scrollTop - ui.doc.offsetTop + ui.scroller.clientHeight / 3
      const page = Math.max(0, Math.min(doc.pages.length - 1, pageAt(probe)))
      placeOutline()
      ui.stPage.textContent = `Side ${num.format(page + 1)} af ${num.format(doc.pages.length)}`
      // The outline marks the last heading above the reading line.
      let active: string | null = null
      for (const h of doc.outline) {
        const at = doc.where(h.flat)
        if (!at) continue
        if (pageTop(at.page) + at.y * PX <= probe) active = h.id
        else break
      }
      for (const a of ui.outlineList.querySelectorAll<HTMLElement>('a')) {
        if (a.dataset.id === active) a.setAttribute('aria-current', 'true')
        else a.removeAttribute('aria-current')
      }
    }

    function plural(n: number, one: string, many: string): string {
      return `${num.format(n)} ${n === 1 ? one : many}`
    }

    const ELEMENT_NAMES: Record<string, string> = {
      'text:table-of-content': 'indholdsfortegnelse',
      'text:alphabetical-index': 'stikordsregister',
      'text:illustration-index': 'figurfortegnelse',
      'text:table-index': 'tabelfortegnelse',
      'text:bibliography': 'litteraturliste',
      'draw:custom-shape': 'figur (tegning)',
      'draw:g': 'gruppe af tegninger',
      'draw:line': 'streg (tegning)',
      'draw:rect': 'rektangel (tegning)',
      'office:annotation': 'kommentar',
    }

    function omissionItems(o: Omissions): string[] {
      const out: string[] = []
      if (o.images) out.push(plural(o.images, 'billede', 'billeder'))
      if (o.frames) out.push(plural(o.frames, 'tekstfelt eller ramme', 'tekstfelter eller rammer'))
      if (o.comments) out.push(plural(o.comments, 'kommentar', 'kommentarer'))
      if (o.footnotes) out.push(`teksten i ${plural(o.footnotes, 'fodnote', 'fodnoter')}`)
      if (o.columns) out.push(`spalter (${plural(o.columns, 'sted', 'steder')} vist som én spalte)`)
      if (o.tracked_changes) out.push('registrerede ændringer (slettet tekst)')
      for (const [k, n] of Object.entries(o.other)) {
        const name = ELEMENT_NAMES[k] ?? `andet indhold (${k})`
        out.push(n === 1 ? name : `${num.format(n)} × ${name}`)
      }
      return out
    }

    function showOmissions(o: Omissions): void {
      const items = omissionItems(o)
      ui.omittedPanel.hidden = true
      ui.stOmitted.setAttribute('aria-expanded', 'false')
      ui.stOmitted.hidden = items.length === 0
      if (!items.length) return
      const short = items.slice(0, 2).join(', ')
      ui.stOmitted.textContent = `Ikke vist: ${short}${items.length > 2 ? ` og ${items.length - 2} mere` : ''}`
      const h = document.createElement('h2')
      h.textContent = 'Det her viser skriv ikke endnu'
      const p = document.createElement('p')
      p.textContent =
        'Det er stadig i filen, og det bliver der, når du gemmer; det er kun visningen, der springer det over. Åbn filen i LibreOffice for at se det.'
      const ul = document.createElement('ul')
      ul.append(
        ...items.map((t) => {
          const li = document.createElement('li')
          li.textContent = t
          return li
        }),
      )
      ui.omittedPanel.replaceChildren(h, p, ul)
    }

    ui.stOmitted.addEventListener('click', () => {
      const open = ui.omittedPanel.hidden
      ui.omittedPanel.hidden = !open
      ui.stOmitted.setAttribute('aria-expanded', `${open}`)
    })
    scope.on(window, 'keydown', (e) => {
      if (e.key === 'Escape' && !ui.omittedPanel.hidden && scope.owns(e)) {
        ui.omittedPanel.hidden = true
        ui.stOmitted.setAttribute('aria-expanded', 'false')
        ui.stOmitted.focus()
      }
    })

    // ------------------------------------------------------------- keyboard regions

    const keys = keysDialog(scope, () => {
      if (current && editing) editing.focus()
      else ui.fileBtn.focus()
    })
    const para = paragraphDialog(
      scope,
      announce,
      () => (current ? editing : null),
      () => ui.fileBtn.focus(),
    )
    const pageSetup = pageSetupDialog(
      scope,
      announce,
      () => (current ? editing : null),
      () => ui.fileBtn.focus(),
    )
    const links = linkDialog(
      scope,
      announce,
      () => (current ? editing : null),
      () => ui.fileBtn.focus(),
    )
    const rotation = rotationDialog(
      scope,
      () => (current ? editing : null),
      () => ui.fileBtn.focus(),
    )
    const dates = dateDialog(
      scope,
      () => (current ? editing : null),
      () => ui.fileBtn.focus(),
    )
    const chars = charDialog(
      scope,
      announce,
      () => (current ? editing : null),
      () => ui.fileBtn.focus(),
    )
    fillShortcuts(scope.root)
    const focusRegion = regions(scope, {
      focusDocument() {
        if (!current || !editing) return false
        editing.focus()
        return true
      },
      closeMenus() {
        closeMenu(false)
        closeFormat(false)
        closeTable(false)
        closeFile(false)
        closeInsert(false)
      },
    })
    $('skip').addEventListener('click', (e) => {
      e.preventDefault()
      focusRegion('document')
    })

    if (standalone) {
      await recent()
      await samples()
    }

    // ------------------------------------------------------------- co-editing (the embed's `collab`)

    /** What the sync may use of the editor: see `collab-api.ts`. */
    function collabContext(): EditorContext {
      return {
        session,
        doc: () => current,
        overlay,
        get readOnly() {
          return readOnly
        },
        // The sync service may lock a person out and let them back in; a host's own readOnly stays.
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
        setConnectionState: showConnection,
        root,
      }
    }

    /**
     * Tabs of this browser with the same document open merge their edits
     * (`tabs.ts`); in development and tests `?collab=ws://…` joins a sync
     * service in the standalone app. The embed's `collab` is started once,
     * after the file is open.
     */
    function startTabSync(): void {
      for (const f of disposers.splice(0)) f()
      tabs?.stop()
      tabs = null
      collab = null
      if (!editing) return
      const q = new URLSearchParams(location.search)
      const url = import.meta.env.DEV ? q.get('collab') : null
      if (url) {
        void import('./collab').then(({ startCollab }) => {
          if (scope.isDisposed) return
          collab = startCollab(collabContext(), {
            connect: async () => ({ url, readOnly: q.get('ro') === '1' }),
            user: { id: q.get('user') ?? 'u', name: q.get('name') ?? 'Jeg', color: '#1565c0' },
          })
          Object.assign(window, { skrivCollab: collab })
        })
        return
      }
      // The key is known once the record is settled (see `Local.docKey`).
      const opened = current
      void local.docKey().then((key) => {
        if (!key || current !== opened || tabs || scope.isDisposed) return
        tabs = startTabs(collabContext(), key, {
          onSaved: () => local.baseChanged(),
          onShared: () => local.shared(),
        })
      })
    }

    function showConnection(state: ConnectionState, text: string): void {
      ui.stCollab.hidden = false
      ui.stCollab.textContent = text
      ui.stCollab.dataset.state = state
    }

    // ------------------------------------------------------------- start

    cleanups.push(() => {
      clearTimeout(wordsTimer)
      clearTimeout(noteTimer)
      clearTimeout(resizeTimer)
      clearTimeout(autosaveTimer)
      cancelAnimationFrame(pillFrame)
      selectionSubs.clear()
      updateSubs.clear()
      for (const f of disposers.splice(0)) f()
      tabs?.stop()
      tabs = null
      collab?.stop()
      collab = null
      proofing.dispose()
      find.dispose()
      flow?.dispose()
      editing?.dispose()
      current?.dispose()
    })
    applyReadOnly()

    if (embed) {
      const { file } = embed
      const stored = embed.docId ? await local.recover(file.bytes) : null
      const origin = embed.docId ? await sha256(file.bytes) : undefined
      const opened = await open(
        stored?.odt ?? file.bytes,
        file.name,
        null,
        stored ?? undefined,
        origin,
      )
      if (!opened) throw new Error(ui.error.textContent || 'skriv kunne ikke åbne filen')
      if (stored) {
        // Edits a crash or a closed tab left: they are the document now, and unsaved.
        note('Ændringer, der ikke var gemt, er gendannet.')
        edited()
      }
      emitState(true)
      if (embed.collab && !destroyed) {
        const { startCollab }: { startCollab: StartCollab } = await import('./collab')
        collab = startCollab(collabContext(), embed.collab)
      }
    }

    return { destroy, save: saveNow, focus, setTheme, setReadOnly }
  }
}
