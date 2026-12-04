// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

// Live co-editing. Placeholder until the sync is built: the editor calls
// `startCollab` when the host passes `collab`, and this one does nothing.
// What the sync may use of the editor is `EditorContext` (`collab-api.ts`).

import type { CollabConfig, CollabHandle, EditorContext } from './collab-api'

export function startCollab(_context: EditorContext, _config: CollabConfig): CollabHandle {
  return { stop() {} }
}
