// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

// What the editor lends to live co-editing (`collab.ts`), and the one hook
// that starts it: in the embed, when the host passes `options.collab`,
// `editor.ts` imports `./collab` and calls `startCollab(context, config)`.
// Nothing else of the editor is reached from there; extend this file when
// the sync needs more, and keep what is here small.

import type { Session } from '@skriv/core'
import type { Doc, Outcome, Pos } from './core'

/** The host's side of a co-editing session (`SkrivMountOptions.collab` in the embed contract). */
export interface CollabConfig {
  /**
   * A fresh ticket every time it is called: Birk's tickets are good for a
   * minute and once, so every connect, and every reconnect, asks again.
   * `readOnly`: the person may follow but not edit (the sync service decides).
   */
  connect(): Promise<{ url: string; readOnly: boolean }>
  user: { id: string; name: string; color: string }
}

/** What `startCollab` gives back. */
export interface CollabHandle {
  /** Leave the session: close the connection, remove what was drawn. Called by `destroy()`. */
  stop(): void
  /**
   * The id of the sync session, once there is one. It goes to the host's
   * `save` as `info.session`, so that everyone's saves make one version.
   */
  sessionId?(): string | undefined
  /** Open the version history panel (Filer › Versionshistorik…); absent when the connection has none. */
  openVersions?(): void
}

/** Where the connection to the sync service stands. */
export type ConnectionState = 'connected' | 'reconnecting' | 'offline' | 'incompatible'

export type StartCollab = (context: EditorContext, config: CollabConfig) => CollabHandle

/** What the sync may use of the editor. */
export interface EditorContext {
  /** The core's session: the document (a Loro doc inside) the sync reads updates from and applies them to. */
  readonly session: Session
  /** The open document's view cache (pages, paragraphs, `locate`, …): the document that is open now, or null. */
  doc(): Doc | null
  /**
   * A layer over the pages, in the pages' pixel coordinates (as the local
   * caret is drawn: `Doc.locate` and `PX`/`pageTop` in `geometry.ts`). Remote
   * carets and selections go here; they are the sync's to add and remove.
   */
  readonly overlay: HTMLElement
  /**
   * Re-render after remote changes were applied to the session: `out` is the
   * outcome the core gave for them (pages to read again, whether the
   * structure changed). The local caret is not moved: put it where the
   * remote edit left it with `select`. The document counts as edited, so the
   * host's autosave saves it.
   */
  applyRemote(out: Outcome): void
  /** The local caret and selection, as [paragraph, offset] positions (`anchor` is where it started). */
  selection(): { anchor: Pos; head: Pos }
  /** Move and draw the local selection (also scrolls the caret into view unless told not to). */
  select(anchor: Pos, head?: Pos, scroll?: boolean): void
  /** Called after the caret or selection moved, or changed look. Returns the way to stop. */
  onSelectionChange(fn: () => void): () => void
  /** Called after every local edit (typing, formatting, undo, redo, replace) has been applied: the sync sends it. Returns the way to stop. */
  onLocalUpdate(fn: () => void): () => void
  /** The sync service says this person may only follow (or may edit again). */
  setReadOnly(on: boolean): void
  readonly readOnly: boolean
  /** Something to undo when the editor is destroyed (a listener, a timer). */
  onDispose(fn: () => void): void
  /** Something to say to a screen reader, politely (the editor's live region). */
  announce?(msg: string): void
  /** The connection's state for the status bar ("Forbundet", "Forbinder igen…", "Offline – ændringer gemmes lokalt"). */
  setConnectionState?(state: ConnectionState, text: string): void
  /** Where dialogs go (the editor's own root); the page body when absent. */
  readonly root?: HTMLElement
  /** The editor's Scope (for IDs, listeners, and window access). */
  readonly scope?: import('./scope').Scope
}
