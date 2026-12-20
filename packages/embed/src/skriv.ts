// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

// The embed: `mount(element, options)` as the contract says (contract.ts).
// The editor itself is packages/app (`editor.ts`); this is what it needs to
// live in someone else's page: its stylesheet put in <head> from
// `assetBase`, a root of its own inside the element, and every file it
// loads (wasm, the proofing worker, fonts, dictionaries) addressed from
// `assetBase` instead of from where a bundler happened to put them.

import { createEditor } from '../../app/src/editor'
import '../../app/src/styles'
import type { mount as Mount, SkrivHandle, SkrivMountOptions } from './contract'

export type { SkrivFile, SkrivHandle, SkrivMountOptions } from './contract'

/** The base as an absolute URL with a trailing slash (`assetBase: '/skriv/'`, or 'https://…/'). */
function absolute(base: string): string {
  const url = new URL(base, document.baseURI).href
  return url.endsWith('/') ? url : `${url}/`
}

// One stylesheet per page and base, however many editors use it; taken out with the last one.
const sheets = new Map<string, { link: HTMLLinkElement; users: number; ready: Promise<void> }>()

function useStylesheet(href: string): { ready: Promise<void>; release(): void } {
  let s = sheets.get(href)
  if (!s) {
    const link = document.createElement('link')
    link.rel = 'stylesheet'
    link.href = href
    link.dataset.skriv = ''
    const ready = new Promise<void>((ok, fail) => {
      link.addEventListener('load', () => ok(), { once: true })
      link.addEventListener('error', () => fail(new Error(`skriv: could not load ${href}`)), {
        once: true,
      })
    })
    document.head.append(link)
    s = { link, users: 0, ready }
    sheets.set(href, s)
  }
  const sheet = s
  sheet.users++
  let released = false
  return {
    ready: sheet.ready,
    release() {
      if (released) return
      released = true
      if (--sheet.users > 0) return
      sheet.link.remove()
      sheets.delete(href)
    },
  }
}

export async function mount(
  element: HTMLElement,
  options: SkrivMountOptions,
): Promise<SkrivHandle> {
  const { file } = options
  if (!(file?.bytes instanceof Uint8Array) || (file.format !== 'odt' && file.format !== 'docx'))
    throw new TypeError(
      'skriv: options.file must have bytes (a Uint8Array) and a format (odt or docx)',
    )
  const base = absolute(options.assetBase)
  const css = useStylesheet(`${base}skriv.css`)
  // The editor's own element, inside the host's: the host's element is left as it is.
  const root = document.createElement('div')
  element.append(root)
  try {
    const editor = await createEditor({
      root,
      assets: base,
      wasm: `${base}skriv_wasm_bg.wasm`,
      // Fetched only when a Word document is opened or written.
      docxWasm: `${base}skriv_docx_wasm_bg.wasm`,
      cssReady: css.ready,
      proofing: {
        script: `${base}proofing-worker.js`,
        wasm: `${base}skriv_proofing_wasm_bg.wasm`,
      },
      embed: {
        file,
        readOnly: options.readOnly === true,
        theme: options.theme === 'dark' ? 'dark' : 'light',
        save: options.save,
        ...(options.onStateChange ? { onStateChange: options.onStateChange } : {}),
        ...(options.docId ? { docId: options.docId } : {}),
        ...(options.prefsNamespace ? { prefsNamespace: options.prefsNamespace } : {}),
        ...(options.dictionary ? { dictionary: options.dictionary } : {}),
        ...(options.collab ? { collab: options.collab } : {}),
        ...(options.brandColors ? { brandColors: options.brandColors } : {}),
        ...(options.documentMaster ? { documentMaster: options.documentMaster } : {}),
      },
    })
    let gone = false
    return {
      destroy() {
        if (gone) return
        gone = true
        editor.destroy()
        root.remove()
        css.release()
      },
      save: () => editor.save(),
      focus: () => editor.focus(),
      setTheme: (theme) => editor.setTheme(theme === 'dark' ? 'dark' : 'light'),
    }
  } catch (e) {
    root.remove()
    css.release()
    throw e
  }
}

// The implementation is the contract's `mount`.
const _check: typeof Mount = mount
void _check
