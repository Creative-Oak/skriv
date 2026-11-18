// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

// The start screen's "Seneste dokumenter": what was opened here before, with
// when it was last edited and whether the file has the edits. Rendering only;
// main.ts owns what opening and removing do.

import { type Meta, touched } from './store'

const rtf = new Intl.RelativeTimeFormat('da', { numeric: 'auto' })
const date = new Intl.DateTimeFormat('da-DK', { day: 'numeric', month: 'long' })
const dateYear = new Intl.DateTimeFormat('da-DK', {
  day: 'numeric',
  month: 'long',
  year: 'numeric',
})

/** "for 5 minutter siden", "i går", "12. marts": Danish, relative for the first week. */
export function when(t: number, now = Date.now()): string {
  const s = Math.round((now - t) / 1000)
  if (s < 45) return 'lige nu'
  const m = Math.round(s / 60)
  if (m < 60) return rtf.format(-m, 'minute')
  const h = Math.round(m / 60)
  if (h < 24) return rtf.format(-h, 'hour')
  // Calendar days, so "i går" means yesterday and not "24 hours ago".
  const day = (x: number) => {
    const d = new Date(x)
    return Date.UTC(d.getFullYear(), d.getMonth(), d.getDate()) / 86_400_000
  }
  const days = day(now) - day(t)
  if (days < 7) return rtf.format(-days, 'day')
  const sameYear = new Date(t).getFullYear() === new Date(now).getFullYear()
  return (sameYear ? date : dateYear).format(t)
}

export interface Actions {
  open(id: string): void
  remove(id: string): void
}

/** "Redigeret for 5 minutter siden", or "Åbnet …" when nothing was edited. */
function stamp(m: Meta, now: number): string {
  return m.editedAt ? `Redigeret ${when(m.editedAt, now)}` : `Åbnet ${when(m.openedAt, now)}`
}

/**
 * The list. `section` holds the heading and the list and is hidden when
 * there is nothing to show.
 */
export function renderRecent(
  section: HTMLElement,
  list: HTMLElement,
  metas: Meta[],
  act: Actions,
  now = Date.now(),
): void {
  section.hidden = metas.length === 0
  list.replaceChildren(
    ...metas.map((m) => {
      const li = document.createElement('li')
      li.dataset.id = m.id
      const open = document.createElement('button')
      open.type = 'button'
      open.className = 'recent-open'
      const name = document.createElement('span')
      name.className = 'recent-name'
      name.textContent = m.name
      const meta = document.createElement('span')
      meta.className = 'recent-when'
      meta.textContent = stamp(m, now)
      open.append(name, meta)
      if (m.unsaved) {
        const mark = document.createElement('span')
        mark.className = 'recent-unsaved'
        mark.textContent = 'Ikke gemt i filen'
        open.append(mark)
      }
      open.setAttribute(
        'aria-label',
        `Åbn ${m.name}, ${stamp(m, now).toLowerCase()}${m.unsaved ? ', ikke gemt i filen' : ''}`,
      )
      open.addEventListener('click', () => act.open(m.id))
      const del = document.createElement('button')
      del.type = 'button'
      del.className = 'recent-remove'
      del.textContent = 'Fjern fra listen'
      del.setAttribute('aria-label', `Fjern ${m.name} fra listen`)
      del.addEventListener('click', () => act.remove(m.id))
      li.append(open, del)
      return li
    }),
  )
}

/** The "Fortsæt med …" card: the last document, left with edits the file doesn't have. */
export function renderResume(
  box: HTMLElement,
  button: HTMLButtonElement,
  text: HTMLElement,
  m: Meta | undefined,
  now = Date.now(),
): void {
  const show = !!m?.unsaved
  box.hidden = !show
  if (!m || !show) return
  button.textContent = `Fortsæt med ${m.name}`
  text.textContent = `Du var midt i et dokument med ændringer, der ikke er gemt i filen. ${stamp(m, now)}.`
  button.dataset.id = m.id
}

/** The most recently used document, if that is the one to offer. */
export function resumeCandidate(metas: Meta[]): Meta | undefined {
  const last = [...metas].sort((a, b) => touched(b) - touched(a))[0]
  return last?.unsaved ? last : undefined
}
