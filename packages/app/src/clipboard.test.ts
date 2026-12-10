// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

// Schema validation for untrusted `data-skriv` / `application/x-skriv` JSON
// clipboard payloads so crafted external HTML can never crash paste handlers.

import { describe, expect, it } from 'vitest'
import { type Block, blocksToHtml, isPlainText, parseBlocks } from './clipboard'

describe('parseBlocks', () => {
  it('rejects malformed or hostile payloads', () => {
    const bad = [
      '',
      'not json',
      '{}',
      '[]',
      '[null]',
      '[{"runs":123}]',
      '[{"runs":[{"text":42}]}]',
      '[{"runs":[{"text":"ok","b":"yes"}]}]',
      '[{"runs":[{"text":"ok","size":"12pt"}]}]',
      '[{"runs":[{"text":"ok","marks":{"a":123}}]}]',
      '[{"runs":[{"text":"ok","pic":{"frame":1}}]}]',
      '[{"list":{"ordered":"yes","level":0}}]',
      '[{"heading":"1"}]',
      '[{"table":[[{"runs":123}]]}]',
    ]
    for (const payload of bad) {
      expect(parseBlocks(payload), payload).toBeNull()
    }
  })

  it('accepts well-formed blocks, tables, lists, and pictures', () => {
    const valid: Block[] = [
      {
        runs: [
          { text: 'Hej ', b: true },
          { text: 'verden', color: '#1f4f7a' },
        ],
        heading: 1,
      },
      {
        runs: [{ text: 'Punkt', marks: { 'Δstyle:text-properties|fo:font-family': 'Serif' } }],
        list: { ordered: false, level: 0 },
      },
      {
        table: [[[{ runs: [{ text: 'A1' }] }], [{ runs: [{ text: 'B1' }] }]]],
      },
    ]
    const parsed = parseBlocks(JSON.stringify(valid))
    expect(parsed).toEqual(valid)
    expect(parsed && isPlainText(parsed)).toBe(false)
  })

  it('supports pre-serialized JSON in blocksToHtml', () => {
    const blocks: Block[] = [{ runs: [{ text: 'Hej' }] }]
    const json = JSON.stringify(blocks)
    expect(blocksToHtml(blocks, json)).toBe(blocksToHtml(blocks))
  })
})
