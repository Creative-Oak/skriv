// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

import { describe, expect, it, vi } from 'vitest'
import { CoreCrashed, Guard, guarded, isTrap } from './crash'

class Fake {
  calls = 0
  freed = 0
  ok(): string {
    this.calls++
    return 'ok'
  }
  boom(): string {
    this.calls++
    throw new WebAssembly.RuntimeError('unreachable')
  }
  refuse(): string {
    throw new Error('read-only')
  }
  free(): void {
    this.freed++
  }
}

describe('guarded', () => {
  it('passes calls and ordinary errors through', () => {
    const g = new Guard()
    const f = guarded(new Fake(), g)
    expect(f.ok()).toBe('ok')
    expect(() => f.refuse()).toThrow('read-only')
    expect(g.dead).toBe(false)
  })

  it('marks the module dead on a trap, tells listeners once and stops calling in', () => {
    vi.spyOn(console, 'error').mockImplementation(() => {})
    const g = new Guard(() => 'index out of bounds')
    const seen: string[] = []
    g.onCrash((r) => seen.push(r))
    const raw = new Fake()
    const f = guarded(raw, g)
    expect(() => f.boom()).toThrow(CoreCrashed)
    expect(g.dead).toBe(true)
    expect(g.reason).toContain('index out of bounds')
    const before = raw.calls
    expect(() => f.ok()).toThrow(CoreCrashed)
    expect(raw.calls).toBe(before)
    expect(seen).toHaveLength(1)
  })

  it('does not free a dead module', () => {
    vi.spyOn(console, 'error').mockImplementation(() => {})
    const g = new Guard()
    const raw = new Fake()
    const f = guarded(raw, g)
    f.free()
    expect(raw.freed).toBe(1)
    expect(() => f.boom()).toThrow()
    f.free()
    expect(raw.freed).toBe(1)
  })

  it('recognises traps', () => {
    expect(isTrap(new WebAssembly.RuntimeError('x'))).toBe(true)
    expect(
      isTrap(
        new Error(
          'recursive use of an object detected which would lead to unsafe aliasing in rust',
        ),
      ),
    ).toBe(true)
    expect(isTrap(new Error('read-only'))).toBe(false)
    expect(isTrap('unreachable')).toBe(false)
  })
})
