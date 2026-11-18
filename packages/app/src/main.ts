// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

// Milestone 1: open an ODT and show it paginated by skriv's own engine,
// read only. Files are read in the browser and never leave it.

import './style.css'
import { type Omissions, Opened, start } from './core'
import { render } from './flow'
import { GAP, PX, PX_100, pageTop, setScale } from './geometry'

const $ = <T extends HTMLElement>(id: string) => document.getElementById(id) as T

const ui = {
  title: $('title'),
  state: $('state'),
  open: $<HTMLButtonElement>('open'),
  welcomeOpen: $<HTMLButtonElement>('welcome-open'),
  file: $<HTMLInputElement>('file'),
  zoomOut: $<HTMLButtonElement>('zoom-out'),
  zoomFit: $<HTMLButtonElement>('zoom-fit'),
  zoomIn: $<HTMLButtonElement>('zoom-in'),
  toggleOutline: $<HTMLButtonElement>('toggle-outline'),
  outline: $('outline'),
  outlineList: $('outline-list'),
  scroller: $('scroller'),
  welcome: $('welcome'),
  samples: $('samples'),
  error: $('error'),
  doc: $('doc'),
  stPage: $('st-page'),
  stWords: $('st-words'),
  stOmitted: $<HTMLButtonElement>('st-omitted'),
  stFormat: $('st-format'),
  omittedPanel: $('omitted-panel'),
  drop: $('drop'),
}
const pagesEl = ui.doc.querySelector('.pages') as HTMLElement
const flowEl = ui.doc.querySelector('.flow') as HTMLElement
const num = new Intl.NumberFormat('da-DK')

let current: Opened | null = null
/** Zoom as a factor of 100 %; null fits the page to the window's width. */
let zoom: number | null = null
const ZOOMS = [0.5, 0.67, 0.75, 0.9, 1, 1.1, 1.25, 1.5, 1.75, 2]

setViewControls(false)
const viewer = await start().catch((e: unknown) => {
  showError(`skriv kunne ikke starte: ${String(e)}`)
  throw e
})

// ------------------------------------------------------------- opening

ui.open.addEventListener('click', () => ui.file.click())
ui.welcomeOpen.addEventListener('click', () => ui.file.click())
ui.file.addEventListener('change', () => {
  const f = ui.file.files?.[0]
  if (f) void openFile(f)
  ui.file.value = ''
})

let dragDepth = 0
const hasFiles = (e: DragEvent) => e.dataTransfer?.types.includes('Files') ?? false
addEventListener('dragenter', (e) => {
  if (!hasFiles(e)) return
  dragDepth++
  ui.drop.hidden = false
})
addEventListener('dragleave', () => {
  dragDepth = Math.max(0, dragDepth - 1)
  if (dragDepth === 0) ui.drop.hidden = true
})
addEventListener('dragover', (e) => {
  if (hasFiles(e)) e.preventDefault()
})
addEventListener('drop', (e) => {
  e.preventDefault()
  dragDepth = 0
  ui.drop.hidden = true
  const f = e.dataTransfer?.files[0]
  if (f) void openFile(f)
})

async function openFile(f: File): Promise<void> {
  if (!/\.odt$/i.test(f.name)) {
    showError(
      `«${f.name}» er ikke en .odt-fil. skriv kan endnu kun åbne ODF-tekst (.odt); Word-filer kommer senere.`,
    )
    return
  }
  open(new Uint8Array(await f.arrayBuffer()), f.name)
}

function open(bytes: Uint8Array, name: string): void {
  let doc: Opened
  try {
    doc = new Opened(viewer, bytes)
  } catch (e) {
    showError(`Kunne ikke åbne «${name}»: ${explain(e instanceof Error ? e.message : String(e))}`)
    return
  }
  current = doc
  ui.error.hidden = true
  ui.welcome.hidden = true
  ui.doc.hidden = false
  ui.state.hidden = false
  const title = doc.summary.title ?? name.replace(/\.odt$/i, '')
  ui.title.textContent = title
  document.title = `${title} — skriv`
  setViewControls(true)
  ui.stWords.textContent = `${num.format(doc.summary.words)} ord`
  ui.stFormat.textContent = 'ODF-tekst (.odt)'
  showOmissions(doc.summary.omitted)
  buildOutline()
  layout()
  ui.scroller.scrollTop = 0
  onScroll()
}

/** Samples from the generated corpus, and `?doc=` for a same-origin path. */
async function samples(): Promise<void> {
  try {
    const list: string[] = await (
      await fetch(`${import.meta.env.BASE_URL}samples/index.json`)
    ).json()
    ui.samples.replaceChildren(
      ...list.map((f) => {
        const li = document.createElement('li')
        const a = document.createElement('a')
        a.href = `?doc=samples/${encodeURIComponent(f)}`
        a.textContent = f.replace(/\.odt$/, '').replaceAll('-', ' ')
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
  if (!r.ok) {
    showError(`Kunne ikke hente «${doc}» (${r.status}).`)
    return
  }
  open(
    new Uint8Array(await r.arrayBuffer()),
    decodeURIComponent(url.pathname.split('/').pop() ?? doc),
  )
}

/** The core's errors, in words a person can act on. */
function explain(msg: string): string {
  if (msg.includes('encrypted'))
    return 'filen er beskyttet med en adgangskode, og det kan skriv ikke åbne endnu.'
  if (msg.includes('not a text document'))
    return 'filen er ikke et tekstdokument (måske et regneark, en præsentation eller en tegning).'
  if (msg.includes('Zip') || msg.includes('zip'))
    return 'filen ser ikke ud til at være en gyldig .odt-fil (den kan være beskadiget).'
  return msg
}

function showError(msg: string): void {
  ui.error.textContent = msg
  ui.error.hidden = false
}

// ------------------------------------------------------------- layout and zoom

function scaleNow(): number {
  if (!current) return PX_100
  if (zoom !== null) return zoom * PX_100
  const style = getComputedStyle(ui.scroller)
  const avail =
    ui.scroller.clientWidth - parseFloat(style.paddingLeft) - parseFloat(style.paddingRight)
  return Math.min(PX_100, avail / current.spec.width)
}

function layout(): void {
  if (!current) return
  setScale(scaleNow())
  render(current, pagesEl, flowEl)
  ui.zoomFit.textContent = `${Math.round((PX / PX_100) * 100)} %`
  ui.zoomFit.setAttribute(
    'aria-label',
    zoom === null
      ? 'Zoom: tilpasset bredden'
      : `Zoom ${Math.round(zoom * 100)} %. Tilpas til bredden`,
  )
}

/** Re-render at a new scale, keeping the same spot of the document in view. */
function rezoom(z: number | null): void {
  if (!current) return
  const before = ui.scroller.scrollTop / Math.max(1, ui.doc.offsetHeight)
  zoom = z
  layout()
  ui.scroller.scrollTop = before * ui.doc.offsetHeight
  onScroll()
}

ui.zoomIn.addEventListener('click', () => {
  const now = PX / PX_100
  rezoom(ZOOMS.find((z) => z > now + 0.01) ?? (ZOOMS[ZOOMS.length - 1] as number))
})
ui.zoomOut.addEventListener('click', () => {
  const now = PX / PX_100
  rezoom([...ZOOMS].reverse().find((z) => z < now - 0.01) ?? (ZOOMS[0] as number))
})
ui.zoomFit.addEventListener('click', () => rezoom(null))

let resizeTimer = 0
addEventListener('resize', () => {
  if (zoom !== null) return
  clearTimeout(resizeTimer)
  resizeTimer = setTimeout(() => rezoom(null), 120) as unknown as number
})

function setViewControls(on: boolean): void {
  for (const b of [ui.zoomIn, ui.zoomOut, ui.zoomFit, ui.toggleOutline]) b.disabled = !on
}

// ------------------------------------------------------------- outline

ui.toggleOutline.addEventListener('click', () => {
  const on = ui.toggleOutline.getAttribute('aria-pressed') !== 'true'
  ui.toggleOutline.setAttribute('aria-pressed', `${on}`)
  ui.outline.hidden = !on
  if (zoom === null) rezoom(null)
})

function buildOutline(): void {
  const doc = current
  if (!doc) return
  ui.outline.hidden = ui.toggleOutline.getAttribute('aria-pressed') !== 'true'
  if (doc.outline.length === 0) {
    const li = document.createElement('li')
    li.className = 'empty'
    li.textContent = 'Ingen overskrifter'
    ui.outlineList.replaceChildren(li)
    return
  }
  ui.outlineList.replaceChildren(
    ...doc.outline.map((h) => {
      const li = document.createElement('li')
      const a = document.createElement('a')
      a.href = '#'
      a.dataset.flat = `${h.flat}`
      a.style.paddingLeft = `${8 + (Math.min(h.level, 4) - 1) * 12}px`
      const n = document.createElement('span')
      n.className = 'num'
      n.textContent = h.label ?? ''
      n.hidden = !h.label
      const t = document.createElement('span')
      t.className = 'label'
      t.textContent = h.text
      a.title = h.text
      a.append(n, t)
      a.addEventListener('click', (e) => {
        e.preventDefault()
        goTo(h.flat)
      })
      li.append(a)
      return li
    }),
  )
}

/** Scroll to paragraph `flat` and move focus to it. */
function goTo(flat: number): void {
  const doc = current
  const at = doc?.where(flat)
  if (!doc || !at) return
  ui.scroller.scrollTop = ui.doc.offsetTop + pageTop(doc.spec, at.page) + at.y * PX - 16
  const el = flowEl.querySelector<HTMLElement>(`[data-flat="${flat}"]`)
  if (el) {
    el.tabIndex = -1
    el.focus({ preventScroll: true })
  }
}

// ------------------------------------------------------------- status

ui.scroller.addEventListener('scroll', () => requestAnimationFrame(onScroll), { passive: true })

function onScroll(): void {
  const doc = current
  if (!doc) return
  const ph = doc.spec.height * PX + GAP
  const probe = ui.scroller.scrollTop - ui.doc.offsetTop + ui.scroller.clientHeight / 3
  const page = Math.max(0, Math.min(doc.pages.length - 1, Math.floor(probe / ph)))
  ui.stPage.textContent = `Side ${num.format(page + 1)} af ${num.format(doc.pages.length)}`
  // The outline marks the last heading above the reading line.
  let active: string | null = null
  for (const h of doc.outline) {
    const at = h.page === null ? null : doc.where(h.flat)
    if (!at) continue
    if (pageTop(doc.spec, at.page) + at.y * PX <= probe) active = `${h.flat}`
    else break
  }
  for (const a of ui.outlineList.querySelectorAll<HTMLElement>('a')) {
    if (a.dataset.flat === active) a.setAttribute('aria-current', 'true')
    else a.removeAttribute('aria-current')
  }
}

function plural(n: number, one: string, many: string): string {
  return `${num.format(n)} ${n === 1 ? one : many}`
}

const ELEMENT_NAMES: Record<string, string> = {
  'text:table-of-content': 'indholdsfortegnelse',
  'text:alphabetical-index': 'stikordsregister',
  'text:illustration-index': 'figurfortegnelse',
  'text:table-index': 'tabelfortegnelse',
  'text:bibliography': 'litteraturliste',
  'draw:custom-shape': 'figur (tegning)',
  'draw:g': 'gruppe af tegninger',
  'draw:line': 'streg (tegning)',
  'draw:rect': 'rektangel (tegning)',
  'office:annotation': 'kommentar',
}

function omissionItems(o: Omissions): string[] {
  const out: string[] = []
  if (o.images) out.push(plural(o.images, 'billede', 'billeder'))
  if (o.frames) out.push(plural(o.frames, 'tekstfelt eller ramme', 'tekstfelter eller rammer'))
  if (o.comments) out.push(plural(o.comments, 'kommentar', 'kommentarer'))
  if (o.footnotes) out.push(`teksten i ${plural(o.footnotes, 'fodnote', 'fodnoter')}`)
  if (o.table_borders)
    out.push(`kanter og skygger i ${plural(o.table_borders, 'tabel', 'tabeller')}`)
  if (o.columns) out.push(`spalter (${plural(o.columns, 'sted', 'steder')} vist som én spalte)`)
  if (o.page_styles) out.push(`skift af sidetypografi (${plural(o.page_styles, 'sted', 'steder')})`)
  if (o.header_footer) out.push('sidehoved og sidefod')
  if (o.tracked_changes) out.push('registrerede ændringer (slettet tekst)')
  for (const [k, n] of Object.entries(o.other)) {
    const name = ELEMENT_NAMES[k] ?? `andet indhold (${k})`
    out.push(n === 1 ? name : `${num.format(n)} × ${name}`)
  }
  return out
}

function showOmissions(o: Omissions): void {
  const items = omissionItems(o)
  ui.omittedPanel.hidden = true
  ui.stOmitted.setAttribute('aria-expanded', 'false')
  ui.stOmitted.hidden = items.length === 0
  if (!items.length) return
  const short = items.slice(0, 2).join(', ')
  ui.stOmitted.textContent = `Ikke vist: ${short}${items.length > 2 ? ` og ${items.length - 2} mere` : ''}`
  const h = document.createElement('h2')
  h.textContent = 'Det her viser skriv ikke endnu'
  const p = document.createElement('p')
  p.textContent =
    'Det er stadig i filen; det er kun visningen, der springer det over. Åbn filen i LibreOffice for at se det.'
  const ul = document.createElement('ul')
  ul.append(
    ...items.map((t) => {
      const li = document.createElement('li')
      li.textContent = t
      return li
    }),
  )
  ui.omittedPanel.replaceChildren(h, p, ul)
}

ui.stOmitted.addEventListener('click', () => {
  const open = ui.omittedPanel.hidden
  ui.omittedPanel.hidden = !open
  ui.stOmitted.setAttribute('aria-expanded', `${open}`)
})
addEventListener('keydown', (e) => {
  if (e.key === 'Escape' && !ui.omittedPanel.hidden) {
    ui.omittedPanel.hidden = true
    ui.stOmitted.setAttribute('aria-expanded', 'false')
    ui.stOmitted.focus()
  }
})

await samples()
