// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

// What the sync does with a batch of updates when one of them is damaged or waits for others.

import { describe, expect, it, vi } from 'vitest'
import type { EditorContext } from './collab-api'
import { MAX_WAIT_MS, snapshotDelay } from './local'
import { Replica } from './replica'

function fake(outcome: object) {
  const applied: object[] = []
  const session = {
    sync_start: () => {},
    sync_cursor: () => new Uint8Array(),
    sync_locate: () => [],
    sync_import: () => JSON.stringify(outcome),
    sync_import_batch: () => JSON.stringify(outcome),
  }
  const ctx = {
    session,
    selection: () => ({ anchor: [0, 0], head: [0, 0] }),
    applyRemote: (o: object) => applied.push(o),
    select: vi.fn(),
  } as unknown as EditorContext
  return { replica: new Replica(ctx), applied }
}

const two = [new Uint8Array([1]), new Uint8Array([2])]

describe('Replica.applyAll', () => {
  it('draws what went in before a damaged update, and still reports the failure', () => {
    const { replica, applied } = fake({ ok: false, dirty: [3], structural: false })
    expect(replica.applyAll(two)).toBe(false)
    expect(applied).toHaveLength(1)
  })

  it('reports a failure that changed nothing without drawing', () => {
    const { replica, applied } = fake({ ok: false, dirty: [], structural: false })
    expect(replica.applyAll(two)).toBe(false)
    expect(applied).toHaveLength(0)
  })

  it('notes updates that wait for others', () => {
    const { replica } = fake({ ok: true, dirty: [1], structural: false, pending: true })
    expect(replica.applyAll(two)).toBe(true)
    expect(replica.gap).toBe(true)
  })

  it('takes a plain batch in', () => {
    const { replica, applied } = fake({ ok: true, dirty: [1], structural: false })
    expect(replica.applyAll(two)).toBe(true)
    expect(replica.gap).toBe(false)
    expect(applied).toHaveLength(1)
  })
})

describe('snapshotDelay', () => {
  it('waits for a pause, but never longer than the max wait since the first edit', () => {
    expect(snapshotDelay(0, 0)).toBe(1000)
    expect(snapshotDelay(0, MAX_WAIT_MS - 300)).toBe(300)
    expect(snapshotDelay(0, MAX_WAIT_MS + 5000)).toBe(0)
  })
})
