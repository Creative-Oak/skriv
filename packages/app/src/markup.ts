// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

// The editor's markup (`markup.html`) put in the root element. Its ids are
// prefixed with the scope's prefix, and every attribute that points at an id
// is rewritten with them, so the markup can sit in a page that has ids of
// its own, or beside another editor.

import markup from './markup.html?raw'
import type { Scope } from './scope'

/** Attributes whose value is an id or a list of ids. */
const REFERENCES = ['for', 'aria-controls', 'aria-labelledby', 'aria-describedby', 'aria-owns']

/** Fill the scope's root with the markup, and make it the editor's root (class, theme). */
export function mountMarkup(scope: Scope, theme: 'light' | 'dark' | undefined): void {
  const root = scope.root
  const tpl = scope.document.createElement('template')
  tpl.innerHTML = markup
  if (scope.prefix) {
    const p = scope.prefix
    for (const el of tpl.content.querySelectorAll('[id]')) el.id = p + el.id
    for (const attr of REFERENCES)
      for (const el of tpl.content.querySelectorAll(`[${attr}]`))
        el.setAttribute(
          attr,
          (el.getAttribute(attr) ?? '')
            .split(/\s+/)
            .filter(Boolean)
            .map((id) => p + id)
            .join(' '),
        )
    for (const a of tpl.content.querySelectorAll('a[href^="#"]'))
      a.setAttribute('href', `#${p}${(a.getAttribute('href') ?? '').slice(1)}`)
  }
  root.replaceChildren(tpl.content)
  root.classList.add('skriv-root')
  if (theme) root.dataset.theme = theme
}
