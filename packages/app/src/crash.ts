// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

// A wasm module that panics (the core is built with `panic = "abort"`) traps
// with a `WebAssembly.RuntimeError` and is dead from then on: wasm-bindgen
// keeps the object's borrow flag set, so every later call throws again, and
// anything half-written through it could corrupt what the browser copy
// holds. `guarded` wraps an object of such a module: the first trap marks it
// dead, tells whoever listens (the editor offers a reload; what the browser
// copy has stays as it was) and every later call is refused here, without
// going into the wasm.

/** Thrown for a call into a core that has trapped before. */
export class CoreCrashed extends Error {
  constructor(detail?: string) {
    super(detail ? `skriv has stopped responding: ${detail}` : 'skriv has stopped responding')
    this.name = 'CoreCrashed'
  }
}

/** Whether `e` is what a wasm trap (or the object it left behind) throws. */
export function isTrap(e: unknown): boolean {
  if (typeof WebAssembly !== 'undefined' && e instanceof WebAssembly.RuntimeError) return true
  // What wasm-bindgen throws for a call on an object whose earlier call trapped.
  return (
    e instanceof Error &&
    (e.message.includes('recursive use of an object detected') ||
      e.message.includes('null pointer passed to rust'))
  )
}

/** Whether a trap's stack mentions a wasm file of ours (a host's own wasm is not our business). */
export function isOurTrap(e: unknown, files: string[]): boolean {
  if (!isTrap(e)) return false
  const stack = e instanceof Error ? (e.stack ?? '') : ''
  return files.some((f) => stack.includes(f))
}

export type CrashListener = (reason: string) => void

export class Guard {
  private listeners = new Set<CrashListener>()
  private why: string | null = null
  private freed = false

  /** `panic`: the module's own record of its last panic message, if it keeps one. */
  constructor(private readonly panic?: () => string | undefined) {}

  get dead(): boolean {
    return this.why !== null || this.freed
  }

  get disposed(): boolean {
    return this.freed
  }

  get reason(): string | null {
    return this.why
  }

  /** Mark the session freed during normal teardown so late calls do not trigger crash traps. */
  dispose(): void {
    this.freed = true
  }

  /** Called once, when the module first traps. Returns a function that stops listening. */
  onCrash(fn: CrashListener): () => void {
    this.listeners.add(fn)
    return () => this.listeners.delete(fn)
  }

  /** The module trapped (`e` is what was thrown): from now on it is dead. */
  trap(e: unknown): void {
    if (this.why !== null) return
    let msg = e instanceof Error ? e.message : String(e)
    try {
      const p = this.panic?.()
      if (p) msg = `${p} (${msg})`
    } catch {
      // The record is a convenience.
    }
    this.why = msg
    console.error('skriv: wasm trap:', msg, e)
    for (const f of this.listeners) {
      try {
        f(msg)
      } catch {
        // A listener's own failure doesn't stop the others.
      }
    }
  }

  /** Throws if a trap was seen or the core was disposed. */
  check(): void {
    if (this.why !== null) throw new CoreCrashed(this.why)
    if (this.freed) throw new CoreCrashed('disposed')
  }

  /** Run `fn`; a trap in it kills the guard and is rethrown as `CoreCrashed`. */
  run<T>(fn: () => T): T {
    this.check()
    try {
      return fn()
    } catch (e) {
      if (isTrap(e)) {
        this.trap(e)
        throw new CoreCrashed(this.why ?? undefined)
      }
      throw e
    }
  }
}

/**
 * `target` with every method call watched by `guard`. Methods run with
 * `target` as `this`. `free` is let through (it does not call into the wasm)
 * and skipped once dead, as the object may be in no state to be freed.
 */
export function guarded<T extends object>(target: T, guard: Guard): T {
  const wrapped = new Map<PropertyKey, unknown>()
  return new Proxy(target, {
    get(t, prop) {
      const v = Reflect.get(t, prop, t) as unknown
      if (typeof v !== 'function') return v
      let w = wrapped.get(prop)
      if (!w) {
        w =
          prop === 'free'
            ? () => {
                if (!guard.dead) (v as () => void).call(t)
              }
            : (...args: unknown[]) =>
                guard.run(() => (v as (...a: unknown[]) => unknown).apply(t, args))
        wrapped.set(prop, w)
      }
      return w
    },
  })
}
