// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

// The standalone app: a thin shell that mounts the same editor the embed
// does (`editor.ts`) into a div, and adds what only a page of its own has:
// the start screen, recent documents, files on disk, the browser's copy
// (all inside the editor, switched on by `standalone`), and the theme from
// the system's setting.

import './styles'
import './shell.css'
import { createEditor } from './editor'

const root = document.getElementById('skriv-app') as HTMLElement

// The page follows the system's light or dark setting (the embed is told its host's theme instead).
const dark = matchMedia('(prefers-color-scheme: dark)')
const theme = () => (dark.matches ? 'dark' : 'light')
const params = new URLSearchParams(location.search)

const editor = await createEditor({
  root,
  assets: import.meta.env.BASE_URL,
  standalone: true,
  theme: theme(),
  ...(params.get('input') === 'textarea' ? { input: 'textarea' as const } : {}),
})
dark.addEventListener('change', () => editor.setTheme(theme()))
