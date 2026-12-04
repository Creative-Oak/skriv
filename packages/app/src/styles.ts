// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

// The editor's stylesheets, in the order they apply: imported by the
// standalone app (`main.ts`) and by the embed bundle, which ships them as
// `skriv.css`. All of them are scoped to `.skriv-root` when built
// (`scripts/css-scope.mjs`).

// The chrome's typeface (IBM Plex Sans, SIL OFL 1.1), Latin only, in the
// three weights the chrome uses.
import '@fontsource/ibm-plex-sans/latin-400.css'
import '@fontsource/ibm-plex-sans/latin-500.css'
import '@fontsource/ibm-plex-sans/latin-600.css'
import './style.css'
import './root.css'
