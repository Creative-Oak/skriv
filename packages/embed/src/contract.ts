/**
 * The embed contract of the skriv bundle (/skriv/skriv.js, built from the
 * skriv repository by scripts/fetch-skriv.ts). Birk loads it with a dynamic
 * import() and calls `mount`; nothing else of skriv is reached.
 *
 * This is Birk's apps/web/src/docs/skriv.d.ts (the contract a host was
 * written against) with additions, each marked EXTENSION. One thing is
 * changed, not added: `collab` was `{ url, ticket, user }` ("optional,
 * later"); it is now `{ connect, user }`, so that a single-use ticket is
 * fetched for every connection (see packages/embed/README.md). Everything
 * else added is optional: a host that knows only the original contract
 * keeps working.
 */

export interface SkrivFile {
  name: string
  bytes: Uint8Array
  format: 'odt' | 'docx'
}

export interface SkrivMountOptions {
  file: SkrivFile
  readOnly: boolean
  locale: 'en' | 'da'
  /** Birk passes its resolved theme; skriv follows it */
  theme: 'light' | 'dark'
  /** Called with the full file when skriv saves (Ctrl+S, or debounced autosave when idle ~3s after an edit). Reject to show "Ikke gemt". */
  save(
    bytes: Uint8Array,
    format: 'odt' | 'docx',
    /**
     * EXTENSION. `session`: the sync session's id, present only while this editor is really
     * sharing in a room (connected, first sync done, compatible, allowed to write), so
     * everyone's saves make one version. A client that could not share (refused as
     * incompatible, disconnected before the first sync, read-only) sends no `info`.
     * `version`: with `session`, the Loro version vector of the document that was saved,
     * base64, so a host can tell exactly what the save covered.
     */
    info?: { session?: string; version?: string },
  ): Promise<void>
  onStateChange?(state: { dirty: boolean; saving: boolean; error: string | null }): void
  /**
   * Live co-editing through the sync service. EXTENSION (the shape): `connect`
   * is called for every connection, and every reconnection, so that a
   * one-minute single-use ticket is fetched each time; `readOnly` says the
   * person may follow but not edit.
   */
  collab?: {
    connect(): Promise<{ url: string; readOnly: boolean }>
    user: { id: string; name: string; color: string }
  }
  /** Base URL where the bundle's wasm, fonts and dictionaries are served */
  assetBase: string
  /**
   * EXTENSION: the host's id for this document. Unsaved edits are kept in
   * the browser (IndexedDB) under it, and come back after a crash or a
   * closed tab if the file is still the one they were made from. Without
   * it there is no recovery.
   */
  docId?: string
  /**
   * EXTENSION: names this editor's remembered choices (view options, recent
   * commands, ...) in localStorage as `skriv.embed.<prefsNamespace>.<name>`, so
   * two editors on one page keep their own. Letters, digits, `_` and `-`; any
   * other character becomes `_`. Without it they share `skriv.embed.<name>`.
   */
  prefsNamespace?: string
  /**
   * EXTENSION: where the person's own spelling words are kept (default: this
   * browser's localStorage). Each is called when the dictionary is read,
   * added to or removed from.
   */
  dictionary?: {
    list(): Promise<string[]>
    add(w: string): Promise<void>
    remove(w: string): Promise<void>
  }
  /** EXTENSION: workspace brand colors shown at the top of Skriv's color pickers. */
  brandColors?: readonly { name: string; hex: string }[]
  /** EXTENSION: company document master applied automatically to new blank docs or via Format › Apply company master. */
  documentMaster?: {
    name?: string
    font?: 'Carlito' | 'Liberation Sans' | 'Caladea' | 'Liberation Serif' | string
    headingColor?: string
    logoPlace?: 'footer' | 'header' | 'none'
    logoUrl?: string | null
    logoBytes?: Uint8Array | null
    footerText?: string
    pageNumbers?: 'none' | 'plain' | 'page' | 'of' | 'slash'
    differentFirstPage?: boolean
    tocPreset?: 'modern' | 'classic' | 'compact' | 'minimal'
    tocColor?: string
    autoApply?: boolean
  }
}

export interface SkrivHandle {
  destroy(): void
  save(): Promise<void>
  focus(): void
  /** EXTENSION: follow the host's theme when it changes while the editor is open */
  setTheme(theme: 'light' | 'dark'): void
}

export declare function mount(
  element: HTMLElement,
  options: SkrivMountOptions,
): Promise<SkrivHandle>
