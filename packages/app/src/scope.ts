// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

// What one mounted editor owns of the page: the element it is mounted in,
// the prefix of its ids, and every listener, timer and node it put outside
// that element (on `window`, on `document`, in `<head>`). The editor is
// mounted into any element (the standalone app mounts it into a div of its
// own), so nothing may reach for `document.getElementById`, and nothing may
// outlive `dispose()`.

let serial = 0

export class Scope {
  /** The element the editor lives in (`.skriv-root`). */
  readonly root: HTMLElement
  /** Put before every id of the markup, so two editors, or the host page, never collide. */
  readonly prefix: string
  private readonly undo: (() => void)[] = []
  private disposed = false

  /** Prefix for localStorage preference keys owned by this editor instance. */
  prefPrefix: string
  /** The editor owns the whole page (the standalone app): key presses anywhere are its. */
  readonly page: boolean

  constructor(
    root: HTMLElement,
    opts: { prefix?: string; page?: boolean; prefPrefix?: string } = {},
  ) {
    this.root = root
    this.prefix = opts.prefix ?? `sk${++serial}-`
    this.page = opts.page ?? false
    this.prefPrefix = opts.prefPrefix ?? 'skriv.'
  }

  /**
   * Whether an event on `window` or `document` is meant for this editor: it
   * happened inside the root, or (the standalone app only) nowhere in
   * particular. A host page's own fields and shortcuts are not ours.
   */
  owns(e: Event): boolean {
    const t = e.target
    if (t instanceof Node && this.root.contains(t)) return true
    return this.page && (t === this.document || t === this.document.body || !(t instanceof Node))
  }

  get document(): Document {
    return this.root.ownerDocument
  }

  get window(): Window & typeof globalThis {
    return (this.document.defaultView ?? window) as Window & typeof globalThis
  }

  get isDisposed(): boolean {
    return this.disposed
  }

  /** The id an element of the markup has in this page. */
  id(name: string): string {
    return `${this.prefix}${name}`
  }

  /** The element of the markup with this (unprefixed) id, inside the root. */
  find<T extends HTMLElement = HTMLElement>(name: string): T | null {
    return this.root.querySelector<T>(`[id="${this.id(name)}"]`)
  }

  /** As `find`, for an element the markup must have. */
  $<T extends HTMLElement = HTMLElement>(name: string): T {
    const el = this.find<T>(name)
    if (!el) throw new Error(`skriv: no #${name} in the markup`)
    return el
  }

  /** `querySelector` inside the root, for a selector that names ids as the markup does (`#find-q`). */
  query<T extends HTMLElement = HTMLElement>(selector: string): T | null {
    return this.root.querySelector<T>(this.scoped(selector))
  }

  queryAll<T extends HTMLElement = HTMLElement>(selector: string): T[] {
    return [...this.root.querySelectorAll<T>(this.scoped(selector))]
  }

  /** `#name` in a selector is the markup's id: write it as this page has it. */
  private scoped(selector: string): string {
    return selector.replace(/#([A-Za-z][\w-]*)/g, (_, n: string) => `#${CSS.escape(this.id(n))}`)
  }

  /** A listener that `dispose()` takes off again. Returns the way to take it off sooner. */
  on<K extends keyof WindowEventMap>(
    target: Window,
    type: K,
    fn: (e: WindowEventMap[K]) => void,
    opts?: AddEventListenerOptions | boolean,
  ): () => void
  on<K extends keyof DocumentEventMap>(
    target: Document,
    type: K,
    fn: (e: DocumentEventMap[K]) => void,
    opts?: AddEventListenerOptions | boolean,
  ): () => void
  on(
    target: EventTarget,
    type: string,
    fn: (e: never) => void,
    opts?: AddEventListenerOptions | boolean,
  ): () => void
  on(
    target: EventTarget,
    type: string,
    fn: (e: never) => void,
    opts?: AddEventListenerOptions | boolean,
  ): () => void {
    const l = fn as unknown as EventListener
    target.addEventListener(type, l, opts)
    const off = () => {
      target.removeEventListener(type, l, opts)
      this.forget(off)
    }
    this.undo.push(off)
    return off
  }

  /** Something to undo when the editor is destroyed (a timer, a node in `<head>`, a worker). */
  onDispose(fn: () => void): void {
    this.undo.push(fn)
  }

  /** A timer that does not fire after `dispose()`. Returns a cancel function. */
  timeout(fn: () => void, ms: number): () => void {
    if (this.disposed) return () => {}
    let active = true
    const stop = () => {
      if (!active) return
      active = false
      clearTimeout(t)
      this.forget(stop)
    }
    const t = this.window.setTimeout(() => {
      if (!active) return
      active = false
      this.forget(stop)
      if (!this.disposed) fn()
    }, ms)
    this.undo.push(stop)
    return stop
  }

  /** An animation frame that does not run after `dispose()`. Returns a cancel function. */
  frame(fn: () => void): () => void {
    if (this.disposed) return () => {}
    let active = true
    const stop = () => {
      if (!active) return
      active = false
      cancelAnimationFrame(f)
      this.forget(stop)
    }
    const f = this.window.requestAnimationFrame(() => {
      if (!active) return
      active = false
      this.forget(stop)
      if (!this.disposed) fn()
    })
    this.undo.push(stop)
    return stop
  }

  private forget(fn: () => void): void {
    const i = this.undo.lastIndexOf(fn)
    if (i >= 0) this.undo.splice(i, 1)
  }

  /** Undo everything, newest first. Safe to call twice. */
  dispose(): void {
    if (this.disposed) return
    this.disposed = true
    for (const f of this.undo.reverse()) {
      try {
        f()
      } catch {
        // Whatever it undid is gone with the page.
      }
    }
    this.undo.length = 0
  }
}
