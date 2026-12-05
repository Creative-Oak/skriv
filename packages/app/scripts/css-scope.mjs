// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

// A PostCSS plugin that makes skriv's stylesheets safe in a page that is not
// its own. style.css and proofing.css are written as for a page of their own
// (`:root` for the tokens, `html, body`, `*`, a dark look under
// `prefers-color-scheme`); this puts them under `.skriv-root`, the element
// the editor is mounted in:
//
//   :root, html, body   ->  .skriv-root
//   *                   ->  .skriv-root, .skriv-root *
//   any other selector  ->  .skriv-root <selector>
//   @media (prefers-color-scheme: dark) { X }  ->  X under .skriv-root[data-theme="dark"]
//
// so nothing reaches the host's `body`, `button`, `*`, and the theme is the
// root's `data-theme` (the host's choice), not the system's. A rule that
// already starts with `.skriv-root` is left as it is. Files that are not
// the editor's (the print sheet, which lives in `<body>` on purpose; the
// standalone page's own) are skipped.

const ROOT = '.skriv-root'
const DARK = `${ROOT}[data-theme="dark"]`
const SKIP = /(?:^|[\\/])(print|shell)\.css(?:\?.*)?$/
const FRAMES = /^(-\w+-)?(keyframes|font-face|page|property|counter-style)$/

/** Split a selector list at the commas that are not inside (), [] or a string. */
function split(list) {
  const out = []
  let depth = 0
  let quote = ''
  let cur = ''
  for (const ch of list) {
    if (quote) {
      if (ch === quote) quote = ''
    } else if (ch === '"' || ch === "'") quote = ch
    else if (ch === '(' || ch === '[') depth++
    else if (ch === ')' || ch === ']') depth--
    else if (ch === ',' && depth === 0) {
      out.push(cur.trim())
      cur = ''
      continue
    }
    cur += ch
  }
  if (cur.trim()) out.push(cur.trim())
  return out
}

function scoped(selector, base) {
  if (selector.startsWith(ROOT)) return [selector]
  if (selector === '*') return [base, `${base} *`]
  const top = /^(:root|html|body)(?![\w-])/.exec(selector)
  if (top) {
    const rest = selector.slice(top[0].length).replace(/^\s*body(?![\w-])/, '')
    return [`${base}${rest}`]
  }
  return [`${base} ${selector}`]
}

function isDark(at) {
  return at.name === 'media' && /^\(\s*prefers-color-scheme:\s*dark\s*\)$/.test(at.params.trim())
}

export default function skrivScope() {
  return {
    postcssPlugin: 'skriv-scope',
    Once(root) {
      const file = root.source?.input?.file ?? ''
      if (SKIP.test(file)) return
      // Only the editor's sheets: fontsource's @font-face rules have no selectors to scope.
      root.walkRules((rule) => {
        for (let p = rule.parent; p; p = p.parent) {
          if (p.type === 'atrule' && FRAMES.test(p.name)) return
        }
        let dark = false
        for (let p = rule.parent; p; p = p.parent) {
          if (p.type === 'atrule' && isDark(p)) dark = true
        }
        const base = dark ? DARK : ROOT
        rule.selectors = split(rule.selector).flatMap((s) => scoped(s, base))
      })
      root.walkAtRules((at) => {
        if (!isDark(at)) return
        // The dark look is the root's attribute now: the media query is gone.
        at.replaceWith(at.nodes)
      })
    },
  }
}
skrivScope.postcss = true
