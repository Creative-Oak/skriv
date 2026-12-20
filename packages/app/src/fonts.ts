// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

// Layout font loading on demand: the document says which faces its text uses
// (`Session.begin`), those come first and the page is drawn with them; the
// rest follow in the background (`startBackground`). Each file is fetched once
// and its bytes go to the engine and to the browser (`document.fonts`), so
// what is drawn is what was measured.

import type { Session } from '@skriv/core'

/** The layout fonts: the files the engine lays out with, drawn by the browser too. */
export const FONT_FAMILIES: { name: string; label: string; kind: string }[] = [
  { name: 'Liberation Serif', label: 'Liberation Serif', kind: 'Serif (Times)' },
  { name: 'Liberation Sans', label: 'Liberation Sans', kind: 'Sans (Arial)' },
  { name: 'Carlito', label: 'Carlito', kind: 'Sans (Calibri)' },
  { name: 'Caladea', label: 'Caladea', kind: 'Serif (Cambria)' },
  { name: 'Liberation Mono', label: 'Liberation Mono', kind: 'Monospace' },
]

const FONTS: [file: string, family: string, weight: string, style: string][] = [
  ['LiberationSerif-Regular.ttf', 'Liberation Serif', 'normal', 'normal'],
  ['LiberationSerif-Bold.ttf', 'Liberation Serif', 'bold', 'normal'],
  ['LiberationSerif-Italic.ttf', 'Liberation Serif', 'normal', 'italic'],
  ['LiberationSerif-BoldItalic.ttf', 'Liberation Serif', 'bold', 'italic'],
  ['LiberationSans-Regular.ttf', 'Liberation Sans', 'normal', 'normal'],
  ['LiberationSans-Bold.ttf', 'Liberation Sans', 'bold', 'normal'],
  ['LiberationSans-Italic.ttf', 'Liberation Sans', 'normal', 'italic'],
  ['LiberationSans-BoldItalic.ttf', 'Liberation Sans', 'bold', 'italic'],
  ['LiberationMono-Regular.ttf', 'Liberation Mono', 'normal', 'normal'],
  ['LiberationMono-Bold.ttf', 'Liberation Mono', 'bold', 'normal'],
  ['LiberationMono-Italic.ttf', 'Liberation Mono', 'normal', 'italic'],
  ['LiberationMono-BoldItalic.ttf', 'Liberation Mono', 'bold', 'italic'],
  ['Carlito-Regular.ttf', 'Carlito', 'normal', 'normal'],
  ['Carlito-Bold.ttf', 'Carlito', 'bold', 'normal'],
  ['Carlito-Italic.ttf', 'Carlito', 'normal', 'italic'],
  ['Carlito-BoldItalic.ttf', 'Carlito', 'bold', 'italic'],
  ['Caladea-Regular.ttf', 'Caladea', 'normal', 'normal'],
  ['Caladea-Bold.ttf', 'Caladea', 'bold', 'normal'],
  ['Caladea-Italic.ttf', 'Caladea', 'normal', 'italic'],
  ['Caladea-BoldItalic.ttf', 'Caladea', 'bold', 'italic'],
]

/**
 * Schedule `fn` in a post-paint macrotask turn (rAF -> MessageChannel).
 * Returns a cancel function.
 */
function afterPaint(fn: () => void): () => void {
  let cancelled = false
  let ch: MessageChannel | null = null
  const raf = requestAnimationFrame(() => {
    if (cancelled) return
    if (typeof MessageChannel !== 'undefined') {
      ch = new MessageChannel()
      ch.port1.onmessage = () => {
        if (!cancelled) fn()
      }
      ch.port2.postMessage(null)
    } else {
      fn()
    }
  })
  return () => {
    cancelled = true
    cancelAnimationFrame(raf)
    if (ch) {
      ch.port1.onmessage = null
      ch.port1.close()
      ch.port2.close()
      ch = null
    }
  }
}

export class Fonts {
  private done = new Set<string>()
  private inflight = new Map<string, Promise<void>>()
  private started = false
  private release!: () => void
  /** Settles when the background fetch is over (the proofing worker waits for it). */
  readonly background = new Promise<void>((r) => {
    this.release = r
  })
  /** The document was laid out again because a face it needed arrived late. */
  onRelayout: () => void = () => {}

  /** The faces this instance put in the page, taken out again by `dispose`. */
  private faces: FontFace[] = []
  private disposed = false
  private readonly ac = new AbortController()
  private cancelBg: (() => void) | null = null

  /** `base`: the URL the `fonts/` folder is under (ends with a slash). */
  constructor(
    private readonly session: Session,
    private readonly base: string,
  ) {}

  /** Take the faces out of the page and cancel pending background work. */
  dispose(): void {
    if (this.disposed) return
    this.disposed = true
    this.cancelBg?.()
    this.cancelBg = null
    this.ac.abort()
    for (const f of this.faces) document.fonts.delete(f)
    this.faces = []
    this.release()
  }

  /** Every face is in. */
  get complete(): boolean {
    return this.done.size === FONTS.length
  }

  /** Fetch these face files (by the core's names) into the engine and the browser. */
  load(files: string[]): Promise<void> {
    return Promise.all(files.map((f) => this.one(f))).then(() => {})
  }

  private one(file: string): Promise<void> {
    if (this.done.has(file) || this.disposed) return Promise.resolve()
    let p = this.inflight.get(file)
    if (!p) {
      const face = FONTS.find((f) => f[0] === file)
      if (!face) return Promise.reject(new Error(`unknown font ${file}`))
      p = (async () => {
        const r = await fetch(`${this.base}fonts/${file}`, { signal: this.ac.signal })
        if (!r.ok) throw new Error(`font ${file}: ${r.status}`)
        const buf = await r.arrayBuffer()
        // Destroyed while it was coming: the session is gone with it.
        if (this.disposed) return
        const needsRelayout = this.session.add_face(file, new Uint8Array(buf))
        const f = new FontFace(face[1], buf, { weight: face[2], style: face[3] })
        const loaded = await f.load()
        if (this.disposed) return
        document.fonts.add(loaded)
        this.faces.push(loaded)
        this.done.add(file)
        if (needsRelayout) this.onRelayout()
      })()
      // A failed fetch can be tried again.
      p.catch(() => this.inflight.delete(file))
      this.inflight.set(file, p)
    }
    return p
  }

  /** Every face not here yet. */
  rest(): Promise<void> {
    return this.load(FONTS.map((f) => f[0]))
  }

  /**
   * After the first page paints (or when a hidden tab becomes visible): fetch
   * the remaining faces. Canceled cleanly by `dispose()`.
   */
  startBackground(): void {
    if (this.started || this.disposed) return
    this.started = true
    const run = () => {
      this.cancelBg = null
      if (this.disposed) {
        this.release()
        return
      }
      this.rest()
        .catch(() => {})
        .finally(this.release)
    }
    if (typeof document !== 'undefined' && document.visibilityState === 'hidden') {
      const onVisible = () => {
        if (document.visibilityState !== 'hidden') {
          document.removeEventListener('visibilitychange', onVisible)
          this.cancelBg = afterPaint(run)
        }
      }
      document.addEventListener('visibilitychange', onVisible, { signal: this.ac.signal })
      this.cancelBg = () => document.removeEventListener('visibilitychange', onVisible)
    } else {
      this.cancelBg = afterPaint(run)
    }
  }
}
