// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

// Interactive column resize handles overlaid on the active table's internal
// vertical borders. Dragging a divider shows a crisp guide line and updates
// column widths cleanly in one undo step via `ed.setColumnWidths`.

import type { Doc } from './core'
import type { Editing } from './editing'
import type { Scope } from './scope'

const MIN_COL_PT = 24

export class TableHandles {
  private readonly layer: HTMLDivElement
  private readonly guide: HTMLDivElement
  private drag: {
    colIdx: number
    startX: number
    widths: number[]
    guideLeft: number
    px: number
  } | null = null

  constructor(
    private readonly scope: Scope,
    overlay: HTMLElement,
    private readonly getDoc: () => Doc | null,
    private readonly getEd: () => Editing | null,
  ) {
    const d = scope.document
    this.layer = d.createElement('div')
    this.layer.className = 'table-handles'
    this.guide = d.createElement('div')
    this.guide.className = 'table-resize-guide'
    this.guide.hidden = true
    this.layer.append(this.guide)
    overlay.append(this.layer)
    scope.onDispose(() => this.layer.remove())
    scope.on(scope.window, 'pointermove', (e) => this.onMove(e))
    scope.on(scope.window, 'pointerup', (e) => this.onUp(e))
  }

  sync(): void {
    if (this.drag) return
    const doc = this.getDoc()
    const ed = this.getEd()
    if (!doc || !ed || ed.readOnly || !doc.inTable(ed.head[0])) {
      this.layer.replaceChildren(this.guide)
      this.guide.hidden = true
      return
    }
    const info = doc.tableInfo(ed.head[0])
    if (!info || info.cols < 2) {
      this.layer.replaceChildren(this.guide)
      return
    }
    const loc = doc.locate(ed.head[0], ed.head[1]) as unknown as number[]
    if (loc.length < 5) return
    const page = loc[0] as number
    const cells = doc.cells[page] ?? []
    if (!cells.length) return

    // Find bounding box of the table containing the caret's y coordinate.
    const cy = (loc[3] as number) + (loc[4] as number) / 2
    const rowCells = cells.filter((c) => cy >= c.y - 2 && cy <= c.y + c.h + 2)
    if (!rowCells.length) return
    const minX = Math.min(...rowCells.map((c) => c.x))
    const maxX = Math.max(...rowCells.map((c) => c.x + c.w))
    const tableCells = cells.filter((c) => c.x >= minX - 2 && c.x + c.w <= maxX + 2)
    const topY = Math.min(...tableCells.map((c) => c.y))
    const botY = Math.max(...tableCells.map((c) => c.y + c.h))

    const px = doc.geo.px
    const pageTop = doc.geo.pageTop(page)
    const d = this.scope.document
    const kids: HTMLElement[] = [this.guide]
    let accX = minX
    for (let i = 0; i < info.col_widths.length - 1; i++) {
      accX += info.col_widths[i] ?? 0
      const handle = d.createElement('div')
      handle.className = 'table-col-handle'
      handle.title = 'Drag to resize column'
      const leftPx = Math.round(accX * px)
      Object.assign(handle.style, {
        left: `${leftPx - 4}px`,
        top: `${Math.round(pageTop + topY * px)}px`,
        height: `${Math.round((botY - topY) * px)}px`,
      })
      const widthsCopy = [...info.col_widths]
      handle.addEventListener('pointerdown', (e) => {
        if (e.button !== 0) return
        e.preventDefault()
        e.stopPropagation()
        this.drag = {
          colIdx: i,
          startX: e.clientX,
          widths: widthsCopy,
          guideLeft: leftPx,
          px,
        }
        Object.assign(this.guide.style, {
          left: `${leftPx}px`,
          top: `${Math.round(pageTop + topY * px)}px`,
          height: `${Math.round((botY - topY) * px)}px`,
        })
        this.guide.hidden = false
        handle.setPointerCapture(e.pointerId)
      })
      kids.push(handle)
    }
    this.layer.replaceChildren(...kids)
  }

  private onMove(e: PointerEvent): void {
    const d = this.drag
    if (!d) return
    const dxPt = (e.clientX - d.startX) / d.px
    const a = d.widths[d.colIdx] ?? MIN_COL_PT
    const b = d.widths[d.colIdx + 1] ?? MIN_COL_PT
    const clamped = Math.max(-(a - MIN_COL_PT), Math.min(b - MIN_COL_PT, dxPt))
    this.guide.style.left = `${Math.round(d.guideLeft + clamped * d.px)}px`
  }

  private onUp(e: PointerEvent): void {
    const d = this.drag
    if (!d) return
    this.drag = null
    this.guide.hidden = true
    const dxPt = (e.clientX - d.startX) / d.px
    if (Math.abs(dxPt) < 2) {
      this.sync()
      return
    }
    const a = d.widths[d.colIdx] ?? MIN_COL_PT
    const b = d.widths[d.colIdx + 1] ?? MIN_COL_PT
    const clamped = Math.max(-(a - MIN_COL_PT), Math.min(b - MIN_COL_PT, dxPt))
    const next = [...d.widths]
    next[d.colIdx] = Math.round((a + clamped) * 10) / 10
    next[d.colIdx + 1] = Math.round((b - clamped) * 10) / 10
    this.getEd()?.setColumnWidths(next, performance.now())
    this.sync()
    this.getEd()?.focus()
  }
}
