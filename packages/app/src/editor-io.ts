// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

// Document I/O controller: opening/picking/creating/restoring documents,
// drag-and-drop, standalone File System Access / download saving (with
// concurrency lock and deterministic Blob URL cleanup), embed delivery
// serialization (with IME compositionend autosave and remote-edit force save),
// and print preparation.

import type { Announce } from './a11y'
import type { CollabHandle } from './collab-api'
import { type Core, Doc, type Pos } from './core'
import type { Editing } from './editing'
import type { EmbedConfig } from './editor'
import {
  bytesIn,
  type Format,
  formatLabel,
  formatOf,
  mimeOf,
  nativeFormat,
  OPEN_TYPES,
  prepareFormat,
  withExtension,
} from './formats'
import type { Geometry } from './geometry'
import type { Local } from './local'
import { downloadPdf } from './pdf-export'
import { isPictureFile, PICTURE_TYPES } from './pictures'
import * as print from './print'
import { renderRecent, renderResume, resumeCandidate } from './recent'
import { toBase64 } from './replica'
import type { Scope } from './scope'
import { matches } from './shortcuts'
import { type Stored, sha256 } from './store'
import type { Tabs } from './tabs'

export interface FileHandle {
  name: string
  getFile(): Promise<File>
  createWritable(): Promise<{
    write(data: Blob): Promise<void>
    close(): Promise<void>
    abort?(): Promise<void>
  }>
  queryPermission?(o: { mode: string }): Promise<string>
  requestPermission?(o: { mode: string }): Promise<string>
}

const AUTOSAVE_MS = 3000
const RETRY_MS = 10_000

/** A sample's file name as a title: "danish-municipal-letter.odt" is "Danish municipal letter". */
function sampleName(file: string): string {
  const words = file.replace(/\.odt$/, '').replaceAll('-', ' ')
  return words.charAt(0).toUpperCase() + words.slice(1)
}

/** The core's errors, in words a person can act on. */
function explain(msg: string): string {
  if (msg.includes('encrypted'))
    return 'the file is password-protected, which skriv cannot open yet.'
  if (msg.includes('not a text document'))
    return 'the file is not a text document (it may be a spreadsheet, presentation, or drawing).'
  if (msg.includes('Zip') || msg.includes('zip'))
    return 'the file does not appear to be a valid .odt file (it may be corrupted).'
  return msg
}

export interface EditorIODeps {
  scope: Scope
  core: Core
  geo: Geometry
  local: Local
  assets: string
  standalone: boolean
  embed?: EmbedConfig | undefined
  announce: Announce
  note(msg: string): void
  showError(msg: string): void
  setSaved(saved: boolean, text?: string): void
  getDoc(): Doc | null
  getEditing(): Editing | null
  getCollab(): CollabHandle | null
  getTabs(): Tabs | null
  isReadOnly(): boolean
  isDestroyed(): boolean
  insertPictures(files: File[], at: Pos | null): Promise<void>
  onBeforeOpen(): void
  onOpened(
    doc: Doc,
    bytes: Uint8Array,
    name: string,
    handle: FileHandle | null,
    restored?: Stored,
    origin?: string,
  ): void
  ui: {
    open: HTMLButtonElement
    save: HTMLButtonElement
    welcomeOpen: HTMLButtonElement
    welcomeNew: HTMLButtonElement
    file: HTMLInputElement
    samples: HTMLElement
    resume: HTMLElement
    resumeText: HTMLElement
    resumeBtn: HTMLButtonElement
    recent: HTMLElement
    recentList: HTMLElement
    drop: HTMLElement
    state: HTMLElement
    stateText: HTMLElement
    stSave: HTMLElement
  }
}

export class EditorIO {
  readonly printStats = { pages: 0, sizes: [] as [number, number][], ms: 0, prints: 0 }
  restoredEdits = false
  openingCount = 0

  private fileName = 'document.odt'
  private handle: FileHandle | null = null
  private openSeq = 0
  private openChain: Promise<boolean> = Promise.resolve(true)
  private saveInflight: Promise<void> | null = null

  // Embed delivery state
  private editSeq = 0
  private savedSeq = 0
  private saving = false
  private saveError: string | null = null
  private cancelAutosave: (() => void) | null = null
  private pendingAutosaveAfterCompose = false
  private deliverInflight: Promise<void> | null = null
  private shownState = ''

  // Deterministic download Blob URL lifecycle
  private lastDownloadUrl: string | null = null

  constructor(private readonly d: EditorIODeps) {
    const { scope, ui, standalone, embed } = d
    const win = scope.window

    ui.open.addEventListener('click', () => void this.pick())
    ui.welcomeOpen.addEventListener('click', () => void this.pick())
    ui.welcomeNew.addEventListener('click', () => void this.newDocument())
    ui.save.addEventListener('click', () => void this.save())
    ui.file.addEventListener('change', () => {
      const f = ui.file.files?.[0]
      if (f) void this.openFile(f, null)
      ui.file.value = ''
    })
    if (ui.file.files?.[0]) {
      const f = ui.file.files[0]
      ui.file.value = ''
      void this.openFile(f, null)
    }
    ui.resumeBtn.addEventListener('click', () => {
      if (ui.resumeBtn.dataset.id) void this.restore(ui.resumeBtn.dataset.id)
    })

    // Drag-and-drop
    let dragDepth = 0
    const hasFiles = (e: DragEvent) => e.dataTransfer?.types.includes('Files') ?? false
    const draggingPictures = (e: DragEvent) => {
      const items = [...(e.dataTransfer?.items ?? [])]
      return (
        !!d.getEditing() &&
        items.length > 0 &&
        items.every((i) => i.kind === 'file' && PICTURE_TYPES.includes(i.type))
      )
    }
    const ours = (e: DragEvent) =>
      hasFiles(e) && (standalone || (!d.isReadOnly() && scope.owns(e) && draggingPictures(e)))

    scope.on(win, 'dragenter', (e) => {
      if (!ours(e)) return
      dragDepth++
      const label = ui.drop.firstElementChild
      if (label)
        label.textContent = draggingPictures(e) ? 'Drop image to insert' : 'Drop file to open'
      ui.drop.hidden = false
    })
    scope.on(win, 'dragleave', () => {
      dragDepth = Math.max(0, dragDepth - 1)
      if (dragDepth === 0) ui.drop.hidden = true
    })
    scope.on(win, 'dragover', (e) => {
      if (ours(e)) e.preventDefault()
    })
    scope.on(win, 'drop', (e) => {
      if (!ours(e)) return
      e.preventDefault()
      dragDepth = 0
      ui.drop.hidden = true
      const dropped = [...(e.dataTransfer?.files ?? [])]
      const ed = d.getEditing()
      if (
        !d.isReadOnly() &&
        ed &&
        d.getDoc() &&
        dropped.length > 0 &&
        dropped.every(isPictureFile)
      ) {
        void d.insertPictures(dropped, ed.posAt(e))
        return
      }
      if (!standalone) return
      const item = e.dataTransfer?.items[0] as
        | (DataTransferItem & { getAsFileSystemHandle?: () => Promise<FileHandle | null> })
        | undefined
      const f = e.dataTransfer?.files[0]
      if (!f || !this.confirmDiscard()) return
      const h = item?.getAsFileSystemHandle?.()
      if (h) void h.then((fh) => this.openFile(f, fh)).catch(() => this.openFile(f, null))
      else void this.openFile(f, null)
    })

    // Unload / download cleanup
    scope.on(win, 'beforeunload', (e) => {
      const { session } = d.core
      if (
        embed
          ? this.dirty() && !(embed.docId && d.local.safe())
          : !d.core.guard.dead && session.edited() && !d.local.safe()
      )
        e.preventDefault()
    })
    scope.on(win, 'pagehide', () => this.revokeDownload())

    // Printing
    scope.on(win, 'beforeprint', () => {
      const doc = d.getDoc()
      if (!doc || d.isDestroyed() || d.core.guard.dead) return
      if (!print.isPrepared(scope)) this.preparePrint(doc)
      this.printStats.prints++
    })
    scope.on(win, 'afterprint', () => print.dispose(scope))
    scope.on(
      win,
      'keydown',
      (e) => {
        if (matches(e, 'print')) {
          if (!d.getDoc() || !scope.owns(e)) return
          e.preventDefault()
          void this.printDocument(false)
        }
      },
      true,
    )
  }

  dispose(): void {
    this.cancelAutosave?.()
    this.cancelAutosave = null
    this.pendingAutosaveAfterCompose = false
    this.revokeDownload()
    print.dispose(this.d.scope)
  }

  onCrash(msg: string): void {
    this.cancelAutosave?.()
    this.cancelAutosave = null
    this.pendingAutosaveAfterCompose = false
    this.saveError = msg
    this.emitState()
  }

  dirty(): boolean {
    return this.editSeq !== this.savedSeq
  }

  /** Called when read-only is lifted in embed mode so pending edits deliver. */
  resumeAutosaveIfDirty(): void {
    if (this.d.embed && !this.d.isReadOnly() && this.dirty()) this.scheduleAutosave(AUTOSAVE_MS)
  }

  /** Called deterministically from `Editing`'s `compositionend` callback. */
  onCompositionEnd(): void {
    if (!this.pendingAutosaveAfterCompose) return
    this.pendingAutosaveAfterCompose = false
    if (this.d.isDestroyed() || this.d.isReadOnly() || this.d.core.guard.dead) return
    void this.deliver(false).catch(() => undefined)
  }

  private confirmDiscard(): boolean {
    if (this.d.core.guard.dead) return true
    return (
      !this.d.core.session.edited() ||
      this.d.local.safe() ||
      confirm('The document has unsaved changes. Continue anyway?')
    )
  }

  // ------------------------------------------------------------- opening

  async pick(): Promise<void> {
    if (!this.confirmDiscard()) return
    const fsa = this.d.scope.window as unknown as {
      showOpenFilePicker?: (o: object) => Promise<FileHandle[]>
    }
    if (fsa.showOpenFilePicker) {
      try {
        const [h] = await fsa.showOpenFilePicker({ types: OPEN_TYPES, multiple: false })
        if (h && !this.d.isDestroyed()) await this.openFile(await h.getFile(), h)
      } catch {
        // Cancelled.
      }
      return
    }
    this.d.ui.file.click()
  }

  async newDocument(): Promise<void> {
    if (!this.d.standalone || !this.confirmDiscard()) return
    let bytes: Uint8Array
    try {
      const r = await fetch(`${this.d.assets}blank.odt`)
      if (!r.ok) throw new Error(`${r.status}`)
      bytes = new Uint8Array(await r.arrayBuffer())
    } catch {
      this.d.showError('Could not create a new document.')
      return
    }
    if (this.d.isDestroyed() || this.d.core.guard.dead) return
    await this.open(bytes, 'New document.odt')
  }

  async openFile(f: File, h: FileHandle | null): Promise<void> {
    if (!formatOf(f.name)) {
      this.d.showError(
        `"${f.name}" is neither an .odt nor a .docx file. skriv opens ODF text and Word documents.`,
      )
      return
    }
    const bytes = new Uint8Array(await f.arrayBuffer())
    if (this.d.isDestroyed() || this.d.core.guard.dead) return
    await this.open(bytes, f.name, h)
  }

  /**
   * Serialized document open: locks `current` inside the serialized turn right
   * before `Doc.open`, ignores stale completions via `openSeq`, and guards
   * post-await against destroy/crash.
   */
  open(
    bytes: Uint8Array,
    name: string,
    h: FileHandle | null = null,
    restored?: Stored,
    origin?: string,
  ): Promise<boolean> {
    const seq = ++this.openSeq
    const run = this.openChain.then(() =>
      this.openSerialized(seq, bytes, name, h, restored, origin),
    )
    this.openChain = run.catch(() => false)
    return run
  }

  private async openSerialized(
    seq: number,
    bytes: Uint8Array,
    name: string,
    h: FileHandle | null,
    restored: Stored | undefined,
    origin: string | undefined,
  ): Promise<boolean> {
    const { core, geo, local } = this.d
    if (this.d.isDestroyed() || core.guard.dead || seq !== this.openSeq) return false
    const leaving = this.d.getDoc()
    if (leaving) leaving.readOnly = true
    const unlock = () => {
      if (leaving && this.d.getDoc() === leaving) leaving.readOnly = this.d.isReadOnly()
    }
    local.flush()
    let doc: Doc
    this.restoredEdits = false
    this.openingCount++
    try {
      doc = await Doc.open(core, bytes, restored?.snapshot ?? undefined, geo)
      if (this.d.isDestroyed() || core.guard.dead || seq !== this.openSeq) {
        doc.dispose()
        return false
      }
      this.restoredEdits = !!restored
      doc.readOnly = this.d.isReadOnly()
    } catch (e) {
      if (this.d.isDestroyed() || core.guard.dead || seq !== this.openSeq) {
        unlock()
        return false
      }
      const why = explain(e instanceof Error ? e.message : String(e))
      let fallback: Doc | null = null
      if (restored?.snapshot && !core.guard.dead) {
        const kept = await local.setAside(restored)
        if (this.d.isDestroyed() || core.guard.dead || seq !== this.openSeq) {
          unlock()
          return false
        }
        try {
          fallback = await Doc.open(core, bytes, undefined, geo)
          if (this.d.isDestroyed() || core.guard.dead || seq !== this.openSeq) {
            fallback.dispose()
            return false
          }
          fallback.readOnly = this.d.isReadOnly()
          this.d.note(
            kept
              ? `Browser edits could not be restored (${why}). They are still kept in Recent documents.`
              : `Browser edits could not be restored (${why}).`,
          )
          restored = undefined
        } catch {
          // The file itself does not open either: the error below.
        }
      }
      if (!fallback) {
        unlock()
        this.d.showError(
          restored
            ? `Could not restore "${name}" with its edits: ${why} They are still saved in the browser.`
            : `Could not open "${name}": ${why}`,
        )
        return false
      }
      doc = fallback
    } finally {
      this.openingCount--
    }
    this.fileName = name
    this.handle = h
    this.d.onBeforeOpen()
    this.d.onOpened(doc, bytes, name, h, restored, origin)
    return true
  }

  async recent(): Promise<void> {
    const metas = await this.d.local.list()
    if (this.d.isDestroyed()) return
    const { ui } = this.d
    renderResume(ui.resume, ui.resumeBtn, ui.resumeText, resumeCandidate(metas))
    renderRecent(ui.recent, ui.recentList, metas, {
      open: (id) => void this.restore(id),
      remove: (id) => void this.forget(id),
    })
  }

  async restore(id: string): Promise<void> {
    const stored = await this.d.local.load(id)
    if (this.d.isDestroyed()) return
    if (!stored) {
      this.d.note('This document is no longer stored in the browser.')
      await this.recent()
      return
    }
    await this.open(
      stored.odt,
      stored.meta.name,
      (stored.meta.handle as FileHandle | undefined) ?? null,
      stored,
    )
  }

  async forget(id: string): Promise<void> {
    const m = (await this.d.local.list()).find((x) => x.id === id)
    if (this.d.isDestroyed()) return
    if (
      m?.unsaved &&
      !confirm(
        `"${m.name}" has changes that have not been saved to the file. Removing it from the list will lose them. Remove anyway?`,
      )
    )
      return
    await this.d.local.remove(id)
    if (!this.d.isDestroyed()) await this.recent()
  }

  async samples(): Promise<void> {
    const { assets, ui, scope } = this.d
    const ownerDoc = scope.document
    try {
      const list: string[] = await (await fetch(`${assets}samples/index.json`)).json()
      if (this.d.isDestroyed()) return
      ui.samples.replaceChildren(
        ...list.map((f) => {
          const li = ownerDoc.createElement('li')
          const a = ownerDoc.createElement('a')
          a.href = `?doc=samples/${encodeURIComponent(f)}`
          a.textContent = sampleName(f)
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
    if (this.d.isDestroyed()) return
    if (!r.ok) {
      this.d.showError(`Could not fetch "${doc}" (${r.status}).`)
      return
    }
    const bytes = new Uint8Array(await r.arrayBuffer())
    if (this.d.isDestroyed() || this.d.core.guard.dead) return
    await this.open(bytes, decodeURIComponent(url.pathname.split('/').pop() ?? doc))
  }

  // ------------------------------------------------------------- embed delivery

  emitState(silent = false): void {
    const { embed, ui } = this.d
    if (!embed || this.d.isDestroyed()) return
    const state = { dirty: this.dirty(), saving: this.saving, error: this.saveError }
    const key = JSON.stringify(state)
    if (key === this.shownState) return
    this.shownState = key
    const text = this.saving
      ? 'Saving…'
      : this.saveError
        ? 'Unsaved'
        : this.dirty()
          ? 'Unsaved'
          : 'Saved'
    ui.stSave.hidden = false
    ui.stSave.textContent = text
    ui.stSave.title = this.saveError ?? ''
    if (this.saveError) ui.stSave.dataset.failed = ''
    else delete ui.stSave.dataset.failed
    ui.state.hidden = false
    if (!this.dirty() && !this.saving && !this.saveError) ui.state.dataset.saved = ''
    else delete ui.state.dataset.saved
    ui.stateText.textContent = text
    if (silent) return
    try {
      embed.onStateChange?.(state)
    } catch {
      // The host's callback is the host's.
    }
  }

  scheduleAutosave(ms: number): void {
    this.cancelAutosave?.()
    this.cancelAutosave = null
    if (this.d.isDestroyed() || this.d.core.guard.dead) return
    this.cancelAutosave = this.d.scope.timeout(() => {
      this.cancelAutosave = null
      if (this.d.isDestroyed() || this.d.isReadOnly() || this.d.core.guard.dead) return
      // Defer deterministically until IME composition ends (no polling timer).
      if (this.d.getEditing()?.composing) {
        this.pendingAutosaveAfterCompose = true
        return
      }
      void this.deliver(false).catch(() => undefined)
    }, ms)
  }

  edited(remote = false): void {
    if (remote && this.d.getCollab()?.sessionId?.()) return
    this.editSeq++
    this.emitState()
    if (!this.d.isReadOnly()) this.scheduleAutosave(AUTOSAVE_MS)
  }

  /**
   * Deliver bytes to the host (`embed.save`). `force = true` (explicit Ctrl+S
   * or `handle.save()`) also delivers unsaved remote edits when `session.edited()`.
   */
  async deliver(force = false): Promise<void> {
    const { embed, core, local } = this.d
    if (
      !embed ||
      !this.d.getDoc() ||
      this.d.isReadOnly() ||
      this.d.isDestroyed() ||
      core.guard.dead
    )
      return
    while (this.deliverInflight) await this.deliverInflight.catch(() => undefined)
    if (this.d.isDestroyed() || core.guard.dead) return
    const hasChanges = this.dirty() || (force && core.session.edited())
    if (!hasChanges) return
    const seq = this.editSeq
    const fmt = embed.file.format
    const run = (async () => {
      this.cancelAutosave?.()
      this.cancelAutosave = null
      this.pendingAutosaveAfterCompose = false
      this.saving = true
      this.saveError = null
      this.emitState()
      let sent = false
      try {
        await prepareFormat(fmt)
        if (this.d.isDestroyed() || core.guard.dead) return
        const gen = local.generation
        const { odt, out } = bytesIn(core.session, fmt)
        // Marks `awaitingDelivery = true` in Local so pagehide persists even while `session.edited()` is false.
        local.rebase(odt, core.session.rebased())
        const id = this.d.getCollab()?.sessionId?.()
        const info = id
          ? { session: id, version: toBase64(core.session.sync_version()) }
          : undefined
        sent = true
        await embed.save(out, fmt, info)
        if (this.d.isDestroyed()) return
        this.savedSeq = seq
        const origin = await sha256(out)
        if (this.d.isDestroyed()) return
        local.delivered(origin, gen)
      } catch (e) {
        if (this.d.isDestroyed()) return
        this.saveError = (e instanceof Error && e.message) || 'Could not save'
        if (sent && !core.guard.dead) local.undelivered()
        if (!core.guard.dead) this.scheduleAutosave(RETRY_MS)
        throw e
      } finally {
        this.saving = false
        if (!this.d.isDestroyed()) this.emitState()
      }
    })()
    this.deliverInflight = run.then(
      () => {
        this.deliverInflight = null
      },
      () => {
        this.deliverInflight = null
      },
    )
    await run
    if (
      !this.d.isDestroyed() &&
      !core.guard.dead &&
      this.dirty() &&
      !this.saveError &&
      !this.d.isReadOnly()
    )
      this.scheduleAutosave(AUTOSAVE_MS)
  }

  saveNow(): Promise<void> {
    if (this.d.embed) return this.deliver(true)
    return this.save()
  }

  // ------------------------------------------------------------- standalone save & download

  async save(): Promise<void> {
    const { core, embed } = this.d
    if (!this.d.getDoc() || this.d.isDestroyed() || core.guard.dead) return
    if (embed) return this.deliver(true).catch(() => undefined)
    if (this.saveInflight) return this.saveInflight
    const run = this.saveStandalone().finally(() => {
      if (this.saveInflight === run) this.saveInflight = null
    })
    this.saveInflight = run
    return run
  }

  private async saveStandalone(): Promise<void> {
    const { core, local } = this.d
    const targetDoc = this.d.getDoc()
    if (!targetDoc || this.d.isDestroyed() || core.guard.dead) return
    const fmt = nativeFormat(core.session, this.fileName)
    let odt: Uint8Array
    let bytes: Uint8Array
    let gen = 0
    let rebased = false
    try {
      await prepareFormat(fmt)
      if (this.d.isDestroyed() || core.guard.dead || this.d.getDoc() !== targetDoc) return
      gen = local.generation
      ;({ odt, out: bytes } = bytesIn(core.session, fmt))
      rebased = core.session.rebased()
      local.rebase(odt, rebased)
    } catch (e) {
      if (!this.d.isDestroyed())
        this.d.note(`Could not save: ${e instanceof Error ? e.message : String(e)}`)
      return
    }
    const blob = new Blob([bytes as BlobPart], { type: mimeOf(fmt) })
    const fh = this.handle
    if (fh) {
      let w: { abort?: () => Promise<void> } | null = null
      try {
        if (fh.requestPermission) {
          const mode = { mode: 'readwrite' }
          const p = (await fh.queryPermission?.(mode)) ?? 'prompt'
          if (p !== 'granted' && (await fh.requestPermission(mode)) !== 'granted')
            throw new Error('permission')
        }
        if (this.d.isDestroyed() || this.d.getDoc() !== targetDoc) return
        this.d.setSaved(false, 'Saving…')
        const writable = await fh.createWritable()
        w = writable
        await writable.write(blob)
        await writable.close()
        if (this.d.isDestroyed() || this.d.getDoc() !== targetDoc) return
        this.d.setSaved(local.generation === gen)
        this.d.announce('Saved')
        local.saved(odt, fh, rebased, gen)
        this.d.getTabs()?.saved()
        return
      } catch {
        await w?.abort?.().catch(() => undefined)
        if (this.d.isDestroyed() || this.d.getDoc() !== targetDoc) return
      }
    }
    this.download(blob, withExtension(this.fileName, fmt))
    const unchanged = local.generation === gen
    this.d.setSaved(unchanged, unchanged ? 'Saved as download' : undefined)
    this.d.announce('Saved as download')
    local.saved(odt, null, rebased, gen)
    this.d.getTabs()?.saved()
  }

  private revokeDownload(): void {
    if (!this.lastDownloadUrl) return
    URL.revokeObjectURL(this.lastDownloadUrl)
    this.lastDownloadUrl = null
  }

  private download(blob: Blob, name: string): void {
    // Revoke any prior download URL deterministically; keep the current one alive until
    // the next download, pagehide, or editor destroy so Save-As prompts never expire mid-dialog.
    this.revokeDownload()
    const url = URL.createObjectURL(blob)
    this.lastDownloadUrl = url
    const a = this.d.scope.document.createElement('a')
    a.href = url
    a.download = name
    a.click()
  }

  async saveAs(fmt: Format): Promise<void> {
    const { core, local } = this.d
    const targetDoc = this.d.getDoc()
    if (!targetDoc || this.d.isDestroyed() || core.guard.dead) return
    try {
      await prepareFormat(fmt)
      if (this.d.isDestroyed() || core.guard.dead || this.d.getDoc() !== targetDoc) return
      const { odt, out } = bytesIn(core.session, fmt)
      local.rebase(odt, core.session.rebased())
      this.download(
        new Blob([out as BlobPart], { type: mimeOf(fmt) }),
        withExtension(this.fileName, fmt),
      )
      this.d.note(`Saved as ${formatLabel(fmt)} (a copy; the open file is unchanged).`)
    } catch (e) {
      if (!this.d.isDestroyed())
        this.d.note(`Could not save: ${e instanceof Error ? e.message : String(e)}`)
    }
  }

  // ------------------------------------------------------------- printing

  private preparePrint(doc: Doc): print.Prepared {
    doc.refreshFields()
    const p = print.prepare(this.d.scope, doc)
    Object.assign(this.printStats, { pages: p.pages, sizes: p.sizes, ms: p.ms })
    return p
  }

  async exportPdf(): Promise<void> {
    const doc = this.d.getDoc()
    if (!doc || this.d.isDestroyed() || this.d.core.guard.dead) return
    try {
      doc.refreshFields()
      const name = this.fileName.replace(/\.(odt|docx)$/i, '') || 'document'
      await downloadPdf(doc, name)
      this.d.note(`Exported ${name}.pdf`)
    } catch (e) {
      if (!this.d.isDestroyed())
        this.d.note(`Could not export PDF: ${e instanceof Error ? e.message : String(e)}`)
    }
  }

  async printDocument(pdf: boolean): Promise<void> {
    const doc = this.d.getDoc()
    if (!doc || this.d.isDestroyed() || this.d.core.guard.dead) return
    if (pdf) this.d.note('Choose "Save as PDF" as the printer in the print dialog.')
    const p = this.preparePrint(doc)
    await print.imagesReady(p.root)
    if (this.d.isDestroyed() || this.d.core.guard.dead || this.d.getDoc() !== doc) return
    this.d.scope.window.print()
  }
}
