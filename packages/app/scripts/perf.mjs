// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

// Measure the core in Chromium: opening the 100-page letter, typing
// (Session.insert, one character at a time into a long paragraph; mean of 200), Enter
// (Session.split; mean of 20) and save. Needs a dev server (window.skriv exists only
// in development): `pnpm dev`, then `node scripts/perf.mjs [url] [runs]`.
// Prints one JSON object of medians in milliseconds.

import { chromium } from '@playwright/test'

const url = process.argv[2] ?? 'http://localhost:5190/'
const runs = Number(process.argv[3] ?? 5)

const median = (a) => [...a].sort((x, y) => x - y)[Math.floor(a.length / 2)]

async function once(browser) {
  const page = await browser.newPage()
  await page.goto(`${url}?doc=samples/large/letter-100.odt`)
  await page.waitForFunction(() => window.skriv?.doc, null, { timeout: 120_000 })
  const r = await page.evaluate(async () => {
    const { doc, session } = window.skriv
    const Doc = doc.constructor
    const bytes = new Uint8Array(await (await fetch('samples/large/letter-100.odt')).arrayBuffer())
    const t = (f) => {
      const a = performance.now()
      f()
      return performance.now() - a
    }
    const out = {}
    // Open: parse, lay out, read every page.
    let d
    out.open = t(() => {
      d = new Doc(session, bytes)
    })
    out.pages = d.pages.length
    // A long paragraph in the middle of the document.
    let flat = 0
    for (let i = Math.floor(d.paras.length / 2); i < d.paras.length; i++)
      if (d.length(i) > 200 && d.s.editable(i)) {
        flat = i
        break
      }
    // performance.now() has 0.1 ms resolution here: time the batch, report the mean.
    out.typing = [
      t(() => {
        for (let i = 0; i < 200; i++) d.insert([flat, 20 + i], 'x', 1000 + i * 10)
      }) / 200,
    ]
    out.enter = [
      t(() => {
        for (let i = 0; i < 20; i++) d.split([flat + i, 5], 500000 + i * 5000)
      }) / 20,
    ]
    const save = []
    for (let i = 0; i < 5; i++) save.push(t(() => d.s.save()))
    out.save = save
    return out
  })
  await page.close()
  return r
}

const browser = await chromium.launch()
const rs = []
for (let i = 0; i < runs; i++) rs.push(await once(browser))
await browser.close()
const m = (k) => median(rs.flatMap((r) => (Array.isArray(r[k]) ? r[k] : [r[k]])))
console.log(
  JSON.stringify(
    {
      pages: rs[0].pages,
      openMs: m('open'),
      typingMs: m('typing'),
      enterMs: m('enter'),
      saveMs: m('save'),
      runs,
    },
    null,
    1,
  ),
)
