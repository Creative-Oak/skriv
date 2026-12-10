// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

export function ticket(name: string, user: string, mode?: 'rw' | 'ro'): string

export interface Relay {
  port: number
  /** The WebSocket address of `room` for a person (the ticket is made from the three). */
  url(room: string, name: string, user: string, mode?: 'rw' | 'ro'): string
  /** Close every connection (a network drop). */
  drop(): void
  rooms: Map<string, { members: Set<unknown> }>
  close(): Promise<void>
}

export function startRelay(port?: number): Promise<Relay>
