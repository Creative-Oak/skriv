// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

// The picture bar and the picture menu. With a picture selected, a visual
// floating toolbar stands over its frame with instant wrap-mode icons, quick
// Left / Center / Right alignment, a descriptive placement popover, and
// Crop / Rotate / Caption / Size actions.

import type { PageImage, PictureAnchor, PictureMode, PicturePlacement } from './core-types'
import type { Geometry } from './geometry'
import { menuKeys } from './menus'
import type { Scope } from './scope'

export interface PictureChoice {
  label: string
  short?: string
  desc?: string
  mode: PictureMode
  anchor: PictureAnchor | ''
}

export type PictureAlign = 'left' | 'center' | 'right'

export interface PictureStylePreset {
  id: string
  label: string
  desc: string
}

export const PICTURE_STYLES: readonly PictureStylePreset[] = [
  { id: '', label: 'None', desc: 'Original image with no shadow or border' },
  { id: 'shadow', label: 'Soft shadow', desc: 'Subtle drop shadow for clean lift' },
  { id: 'elevated', label: 'Elevated shadow', desc: 'Deeper floating card shadow' },
  { id: 'rounded', label: 'Rounded corners', desc: 'Smooth rounded corners' },
  { id: 'card', label: 'Rounded + shadow', desc: 'Modern rounded card with soft shadow' },
  { id: 'frame', label: 'Thin frame', desc: 'Crisp subtle border around the image' },
]

/** What else the menu does with a picture: trim it, turn it, or snap it to a page edge. */
export type PictureAction =
  | 'crop'
  | 'reset-crop'
  | 'rotate-left'
  | 'rotate-right'
  | 'rotation'
  | 'caption'
  | 'size'
  | 'snap-top'
  | 'snap-bottom'

const ACTIONS: { label: string; action: PictureAction }[] = [
  { label: 'Crop', action: 'crop' },
  { label: 'Reset crop', action: 'reset-crop' },
  { label: 'Rotate 90° left', action: 'rotate-left' },
  { label: 'Rotate 90° right', action: 'rotate-right' },
  { label: 'Rotation…', action: 'rotation' },
  { label: 'Caption…', action: 'caption' },
  { label: 'Size and alt text…', action: 'size' },
]

/** What the menu needs to know of the picture to switch entries off. */
export interface PictureState {
  placement: PicturePlacement | null
  /** Horizontal alignment on the page if the picture sits near left, center, or right. */
  align?: PictureAlign | null
  /** Inside a table, list, note, or header/footer: must stay inline until moved to body text. */
  inlineOnly?: boolean
  /** Something is cut off it ("Reset crop" has something to do). */
  cropped: boolean
  /** It is turned ("Crop" waits until it is not). */
  turned: boolean
  /** A text box: no crop or turning (its text is not a picture). */
  box?: boolean
  /** It has a caption ("Caption…" has nothing to do). */
  captioned?: boolean
  /** Current visual frame style preset (`""`, `"shadow"`, `"elevated"`, `"rounded"`, `"card"`, `"frame"`). */
  style?: string
}

/** What the menu offers, in order. */
export const PLACEMENTS: PictureChoice[] = [
  {
    label: 'Auto-flow: top of next page',
    short: 'Auto (top)',
    desc: 'Stays here if it fits; flows to top of next page when page is full',
    mode: 'ht',
    anchor: '',
  },
  {
    label: 'Auto-flow: bottom of next page',
    short: 'Auto (bottom)',
    desc: 'Stays here if it fits; flows to bottom of next page when page is full',
    mode: 'hb',
    anchor: '',
  },
  {
    label: 'Inline with text',
    short: 'Inline',
    desc: 'Moves like a word inside the line',
    mode: 'inline',
    anchor: '',
  },
  {
    label: 'Wrap text',
    short: 'Wrap text',
    desc: 'Text flows around the sides of the image',
    mode: 'square',
    anchor: 'char',
  },
  {
    label: 'Break text',
    short: 'Break text',
    desc: 'Text stays above and below the image',
    mode: 'topbottom',
    anchor: 'char',
  },
  {
    label: 'Behind text',
    short: 'Behind text',
    desc: 'Sits behind text like a background',
    mode: 'behind',
    anchor: 'char',
  },
  {
    label: 'In front of text',
    short: 'In front',
    desc: 'Floats freely over the text',
    mode: 'front',
    anchor: 'char',
  },
  {
    label: 'Fixed on page',
    short: 'Fixed on page',
    desc: 'Stays locked at this spot on the page',
    mode: 'square',
    anchor: 'page',
  },
]

const WRAP_QUICK: { mode: PictureMode; title: string; tip: string }[] = [
  { mode: 'inline', title: 'Inline with text', tip: 'Inline with text — moves inside the line' },
  { mode: 'square', title: 'Wrap text', tip: 'Wrap text — text flows around the sides' },
  { mode: 'topbottom', title: 'Break text', tip: 'Break text — text above and below only' },
  { mode: 'behind', title: 'Behind text', tip: 'Behind text — sits behind text' },
  { mode: 'front', title: 'In front of text', tip: 'In front of text — floats over text' },
]

const ALIGN_QUICK: { align: PictureAlign; title: string }[] = [
  { align: 'left', title: 'Align left (wrap text on right)' },
  { align: 'center', title: 'Center on page' },
  { align: 'right', title: 'Align right (wrap text on left)' },
]

/** The modes with an offset from their anchor: the arrow keys nudge these. */
export const WRAP_MODES: PictureMode[] = ['square', 'topbottom', 'behind', 'front']

/** Which menu entry a placement is: the one it was chosen as (a page anchor is "Fixed on page"). */
export function choiceOf(p: PicturePlacement | null): number {
  if (!p) return -1
  if (p.anchor === 'page' && WRAP_MODES.includes(p.mode)) {
    return p.mode === 'behind' || p.mode === 'front'
      ? PLACEMENTS.findIndex((c) => c.mode === p.mode)
      : PLACEMENTS.length - 1
  }
  return PLACEMENTS.findIndex((c) => c.mode === p.mode)
}

const SVG_NS = 'http://www.w3.org/2000/svg'

function svgEl(doc: Document, tag: string, attrs: Record<string, string>): SVGElement {
  const el = doc.createElementNS(SVG_NS, tag)
  for (const [k, v] of Object.entries(attrs)) el.setAttribute(k, v)
  return el
}

/** Small diagram icon showing how text wraps around an image (or how it aligns). */
function placementIcon(doc: Document, kind: PictureMode | PictureAlign, size = 18): SVGElement {
  const svg = svgEl(doc, 'svg', {
    width: String(size),
    height: String(size),
    viewBox: '0 0 20 20',
    fill: 'none',
    'aria-hidden': 'true',
  })
  const line = (x1: number, y: number, x2: number, opacity = '0.55') =>
    svg.append(
      svgEl(doc, 'line', {
        x1: String(x1),
        y1: String(y),
        x2: String(x2),
        y2: String(y),
        stroke: 'currentColor',
        'stroke-width': '1.6',
        'stroke-linecap': 'round',
        opacity,
      }),
    )
  const box = (x: number, y: number, w: number, h: number, fillOpacity = '0.88') =>
    svg.append(
      svgEl(doc, 'rect', {
        x: String(x),
        y: String(y),
        width: String(w),
        height: String(h),
        rx: '1.5',
        fill: 'currentColor',
        'fill-opacity': fillOpacity,
      }),
    )

  switch (kind) {
    case 'inline':
      line(2, 4, 18)
      line(2, 11.5, 5.5)
      box(7.5, 6.5, 5, 6)
      line(14.5, 11.5, 18)
      line(2, 16, 18)
      break
    case 'square':
      line(2, 4, 18)
      box(2, 7, 7, 6)
      line(11.5, 8.2, 18)
      line(11.5, 11.8, 18)
      line(2, 16, 18)
      break
    case 'topbottom':
      line(2, 3.8, 18)
      box(5, 6.8, 10, 6.4)
      line(2, 16.2, 18)
      break
    case 'behind':
      box(5.5, 5.5, 9, 9, '0.28')
      line(2, 4, 18, '0.85')
      line(2, 8, 18, '0.85')
      line(2, 12, 18, '0.85')
      line(2, 16, 18, '0.85')
      break
    case 'front':
      line(2, 4, 18, '0.4')
      line(2, 8, 18, '0.4')
      line(2, 12, 18, '0.4')
      line(2, 16, 18, '0.4')
      box(5.5, 5.5, 9, 9, '0.95')
      break
    case 'ht':
      box(4.5, 3, 11, 5.5)
      line(2, 12, 18)
      line(2, 16, 18)
      break
    case 'hb':
      line(2, 4, 18)
      line(2, 8, 18)
      box(4.5, 11.5, 11, 5.5)
      break
    case 'left':
      line(2, 4, 18, '0.35')
      box(2, 7, 9, 6)
      line(2, 16, 18, '0.35')
      break
    case 'center':
      line(2, 4, 18, '0.35')
      box(5.5, 7, 9, 6)
      line(2, 16, 18, '0.35')
      break
    case 'right':
      line(2, 4, 18, '0.35')
      box(9, 7, 9, 6)
      line(2, 16, 18, '0.35')
      break
  }
  return svg
}

function shortLabelFor(p: PicturePlacement | null): string {
  if (!p) return 'Position'
  const byMode = PLACEMENTS.find((c) => c.mode === p.mode && c.anchor !== 'page')
  if (p.anchor === 'page' && WRAP_MODES.includes(p.mode))
    return `${byMode?.short ?? 'Fixed'} (fixed)`
  return byMode?.short ?? PLACEMENTS[choiceOf(p)]?.short ?? 'Position'
}

export class PictureBar {
  readonly el: HTMLDivElement
  private readonly docked: boolean
  private readonly button: HTMLButtonElement
  private readonly menu: HTMLDivElement
  private readonly wrapButtons: Map<PictureMode, HTMLButtonElement> = new Map()
  private readonly alignButtons: Map<PictureAlign, HTMLButtonElement> = new Map()
  private readonly styleButton: HTMLButtonElement
  private readonly cropButton: HTMLButtonElement
  private readonly rotateButton: HTMLButtonElement
  private readonly captionButton: HTMLButtonElement
  private readonly sizeButton: HTMLButtonElement
  private onClose: (() => void) | null = null
  private current: PictureState = { placement: null, cropped: false, turned: false }

  constructor(
    private readonly scope: Scope,
    container: HTMLElement,
    private readonly geo: Geometry,
    private readonly pick: (c: PictureChoice) => void,
    private readonly closed: () => void,
    private readonly act: (a: PictureAction) => void = () => undefined,
    private readonly onAlign: (a: PictureAlign) => void = () => undefined,
    private readonly onStyle: (style: string | null) => void = () => undefined,
  ) {
    const doc = scope.document
    this.docked = container.classList.contains('pill-pic')
    this.el = doc.createElement('div')
    this.button = doc.createElement('button')
    this.menu = doc.createElement('div')
    this.styleButton = doc.createElement('button')
    this.cropButton = doc.createElement('button')
    this.rotateButton = doc.createElement('button')
    this.captionButton = doc.createElement('button')
    this.sizeButton = doc.createElement('button')

    const el = this.el
    el.className = 'pic-bar'
    el.hidden = true
    el.setAttribute('role', 'toolbar')
    el.setAttribute('aria-label', 'Picture')

    const sep = () => {
      const s = doc.createElement('span')
      s.className = 'pic-sep'
      s.setAttribute('aria-hidden', 'true')
      return s
    }

    for (const w of WRAP_QUICK) {
      const b = doc.createElement('button')
      b.type = 'button'
      b.className = 'pic-icon-btn'
      b.setAttribute('aria-label', w.title)
      b.setAttribute('aria-pressed', 'false')
      b.title = w.tip
      b.append(placementIcon(doc, w.mode, 17))
      b.addEventListener('pointerdown', (e) => e.stopPropagation())
      b.addEventListener('click', () => {
        const curAnchor = this.current.placement?.anchor
        const anchor: PictureAnchor | '' =
          w.mode === 'inline' ? '' : curAnchor === 'page' ? 'page' : 'char'
        const meta = PLACEMENTS.find((p) => p.mode === w.mode)
        this.pick({ label: meta?.label ?? w.title, mode: w.mode, anchor })
      })
      this.wrapButtons.set(w.mode, b)
      el.append(b)
    }

    el.append(sep())

    for (const a of ALIGN_QUICK) {
      const b = doc.createElement('button')
      b.type = 'button'
      b.className = 'pic-icon-btn'
      b.setAttribute('aria-label', a.title)
      b.setAttribute('aria-pressed', 'false')
      b.title = a.title
      b.append(placementIcon(doc, a.align, 17))
      b.addEventListener('pointerdown', (e) => e.stopPropagation())
      b.addEventListener('click', () => this.onAlign(a.align))
      this.alignButtons.set(a.align, b)
      el.append(b)
    }

    el.append(sep())

    this.button.type = 'button'
    this.button.className = 'pic-place'
    this.button.setAttribute('aria-haspopup', 'menu')
    this.button.setAttribute('aria-expanded', 'false')
    this.button.textContent = this.docked ? 'Position ▴' : 'Position ▾'
    this.button.title = 'Text wrapping, page position, and automatic layout'
    this.button.addEventListener('pointerdown', (e) => e.stopPropagation())
    this.button.addEventListener('click', () => {
      const r = this.button.getBoundingClientRect()
      if (this.menu.hidden) this.openMenu(r.left, r.bottom, this.current, false, r.top)
      else this.closeMenu(true)
    })

    this.styleButton.type = 'button'
    this.styleButton.className = 'pic-act'
    this.styleButton.setAttribute('aria-haspopup', 'menu')
    this.styleButton.setAttribute('aria-expanded', 'false')
    this.styleButton.textContent = this.docked ? 'Style ▴' : 'Style ▾'
    this.styleButton.title = 'Add shadow, rounded corners, or frame border'
    this.styleButton.addEventListener('pointerdown', (e) => e.stopPropagation())
    this.styleButton.addEventListener('click', () => {
      const r = this.styleButton.getBoundingClientRect()
      if (this.menu.hidden || this.menu.dataset.kind !== 'style')
        this.openStyleMenu(r.left, r.bottom, this.current, r.top)
      else this.closeMenu(true)
    })

    const wire = (btn: HTMLButtonElement, cls: string, label: string, action: PictureAction) => {
      btn.type = 'button'
      btn.className = cls
      btn.textContent = label
      btn.addEventListener('pointerdown', (e) => e.stopPropagation())
      btn.addEventListener('click', () => {
        if (!btn.disabled) this.act(action)
      })
    }
    wire(this.cropButton, 'pic-crop', 'Crop', 'crop')
    wire(this.rotateButton, 'pic-act', 'Rotate ↻', 'rotate-right')
    wire(this.captionButton, 'pic-act', 'Caption', 'caption')
    wire(this.sizeButton, 'pic-act', 'Size', 'size')

    el.append(
      this.button,
      sep(),
      this.styleButton,
      this.cropButton,
      this.rotateButton,
      this.captionButton,
      this.sizeButton,
    )
    container.append(el)
    scope.onDispose(() => el.remove())

    const m = this.menu
    m.className = 'pic-menu'
    m.setAttribute('role', 'menu')
    m.setAttribute('aria-label', 'Picture placement')
    m.hidden = true
    scope.root.append(m)
    scope.onDispose(() => m.remove())
    m.addEventListener(
      'keydown',
      menuKeys(m, scope, (byEsc) => this.closeMenu(byEsc), { stopEscape: true, horizontal: false }),
    )
    scope.on(scope.window, 'pointerdown', (e) => {
      const t = e.target as Node
      if (!m.hidden && !m.contains(t) && !el.contains(t)) this.closeMenu(false)
    })
    scope.on(scope.window, 'blur', () => this.closeMenu(false))
    scope.on(scope.window, 'resize', () => this.closeMenu(false))
  }

  /** Stand over `sel`'s frame, or go away. */
  show(sel: { im: PageImage; page: number } | null, current: PictureState): void {
    this.current = current
    const turned = current.turned
    const isBox = !!current.box
    const mode = current.placement?.mode ?? null
    const inlineOnly = !!current.inlineOnly
    for (const [m, b] of this.wrapButtons) {
      b.setAttribute('aria-pressed', String(m === mode))
      const blocked = inlineOnly && m !== 'inline'
      b.disabled = blocked
      const meta = WRAP_QUICK.find((w) => w.mode === m)
      b.title = blocked
        ? 'Images inside tables, lists, or headers stay inline — drag or paste into a body paragraph to wrap text'
        : (meta?.tip ?? '')
    }
    for (const [a, b] of this.alignButtons) {
      b.setAttribute('aria-pressed', String(current.align === a))
      b.disabled = inlineOnly
      const meta = ALIGN_QUICK.find((x) => x.align === a)
      b.title = inlineOnly
        ? 'Images inside tables, lists, or headers stay inline — drag or paste into a body paragraph to align'
        : (meta?.title ?? '')
    }
    this.button.textContent = `${shortLabelFor(current.placement)} ${this.docked ? '▴' : '▾'}`
    this.styleButton.hidden = isBox
    this.styleButton.setAttribute('aria-pressed', String(!!current.style))
    this.cropButton.disabled = turned
    this.cropButton.hidden = isBox
    this.cropButton.title = turned ? 'Set rotation to 0° to crop' : ''
    this.rotateButton.hidden = isBox
    this.sizeButton.hidden = isBox
    this.captionButton.hidden = !!current.captioned
    if (!sel) {
      this.el.hidden = true
      if (!this.menu.hidden) this.closeMenu(false)
      return
    }
    this.el.hidden = false
    if (this.docked) return
    const px = this.geo.px
    const top = this.geo.pageTop(sel.page) + sel.im.y * px
    const y = top > 44 ? top - 42 : top + sel.im.h * px + 8
    const pageW = this.geo.pageWidth(sel.page) * px
    const barW = this.el.offsetWidth || 460
    const center = (sel.im.x + sel.im.w / 2) * px - barW / 2
    const left = Math.max(8, Math.min(center, Math.max(8, pageW - barW - 8)))
    Object.assign(this.el.style, { left: `${Math.round(left)}px`, top: `${Math.round(y)}px` })
  }

  private buttons(): HTMLButtonElement[] {
    return [...this.menu.querySelectorAll<HTMLButtonElement>('button:not(:disabled)')]
  }

  /** Open the descriptive visual placement popover at `(x, y)`. Opens upward if near bottom. */
  openMenu(
    x: number,
    y: number,
    current: PictureState,
    includeActions = false,
    anchorTop?: number,
  ): void {
    const doc = this.scope.document
    this.current = current
    const p = current.placement
    const curMode = p?.mode ?? null
    const curAnchor = p?.anchor ?? 'char'
    const isWrapped = !!curMode && WRAP_MODES.includes(curMode)

    const heading = (text: string) => {
      const h = doc.createElement('div')
      h.className = 'pic-menu-head'
      h.textContent = text
      return h
    }

    const rule = () => {
      const r = doc.createElement('div')
      r.setAttribute('role', 'separator')
      return r
    }

    const richItem = (
      iconKind: PictureMode | null,
      title: string,
      desc: string,
      checked: boolean,
      disabled: boolean,
      onClick: () => void,
    ) => {
      const b = doc.createElement('button')
      b.type = 'button'
      b.className = 'pic-menu-opt'
      b.setAttribute('role', 'menuitemradio')
      b.setAttribute('aria-checked', String(checked))
      if (disabled) {
        b.disabled = true
        b.setAttribute('aria-disabled', 'true')
      }
      if (iconKind) {
        const ico = doc.createElement('span')
        ico.className = 'pic-menu-ico'
        ico.append(placementIcon(doc, iconKind, 20))
        b.append(ico)
      }
      const txt = doc.createElement('span')
      txt.className = 'pic-menu-txt'
      const t = doc.createElement('span')
      t.className = 'pic-menu-title'
      t.textContent = title
      const d = doc.createElement('span')
      d.className = 'pic-menu-desc'
      d.textContent = desc
      txt.append(t, d)
      b.append(txt)
      b.addEventListener('click', () => {
        this.closeMenu(true)
        onClick()
      })
      return b
    }

    const wrapItems = PLACEMENTS.filter(
      (c) =>
        ['inline', 'square', 'topbottom', 'behind', 'front'].includes(c.mode) &&
        c.anchor !== 'page',
    ).map((c) =>
      richItem(
        c.mode,
        c.label,
        c.desc ?? '',
        curMode === c.mode,
        !!current.inlineOnly && c.mode !== 'inline',
        () => {
          const anchor: PictureAnchor | '' =
            c.mode === 'inline' ? '' : curAnchor === 'page' ? 'page' : 'char'
          this.pick({ ...c, anchor })
        },
      ),
    )

    const anchorItems = [
      richItem(
        null,
        'Move with text',
        'Stays with its paragraph as you edit',
        isWrapped && curAnchor !== 'page',
        !isWrapped || !!current.inlineOnly,
        () => {
          if (curMode && WRAP_MODES.includes(curMode))
            this.pick({ label: 'Move with text', mode: curMode, anchor: 'char' })
        },
      ),
      richItem(
        null,
        'Fix position on page',
        'Stays locked at this exact spot on the page',
        isWrapped && curAnchor === 'page',
        !isWrapped || !!current.inlineOnly,
        () => {
          if (curMode && WRAP_MODES.includes(curMode))
            this.pick({ label: 'Fix position on page', mode: curMode, anchor: 'page' })
        },
      ),
      richItem(
        'ht',
        'Pin to top of page',
        'Moves image to the top of this page; text flows below',
        false,
        !!current.inlineOnly,
        () => this.act('snap-top'),
      ),
      richItem(
        'hb',
        'Pin to bottom of page',
        'Moves image to the bottom of this page; text flows above',
        false,
        !!current.inlineOnly,
        () => this.act('snap-bottom'),
      ),
    ]

    const autoItems = PLACEMENTS.filter((c) => c.mode === 'ht' || c.mode === 'hb').map((c) =>
      richItem(c.mode, c.label, c.desc ?? '', curMode === c.mode, !!current.inlineOnly, () =>
        this.pick(c),
      ),
    )

    const inlineNote = current.inlineOnly
      ? (() => {
          const n = doc.createElement('div')
          n.className = 'pic-menu-note'
          n.textContent =
            'This image is inside a table, list, or header and stays inline. Move it to a normal paragraph to wrap text.'
          return [n]
        })()
      : []

    const actions = !includeActions
      ? []
      : (current.box ? ACTIONS.filter((a) => a.action === 'caption') : ACTIONS).map((a) => {
          const b = doc.createElement('button')
          b.type = 'button'
          b.setAttribute('role', 'menuitem')
          b.textContent = a.label
          const off =
            (a.action === 'crop' && current.turned) ||
            (a.action === 'reset-crop' && !current.cropped) ||
            (a.action === 'caption' && current.captioned)
          if (off) {
            b.disabled = true
            b.setAttribute('aria-disabled', 'true')
          }
          b.addEventListener('click', () => {
            this.closeMenu(true)
            this.act(a.action)
          })
          return b
        })

    this.menu.replaceChildren(
      ...inlineNote,
      heading('Text wrapping'),
      ...wrapItems,
      rule(),
      heading('Page position'),
      ...anchorItems,
      rule(),
      heading('Multi-page auto-flow'),
      ...autoItems,
      ...(actions.length ? [rule(), ...actions] : []),
    )
    this.menu.dataset.kind = 'place'
    this.onClose = this.closed
    this.menu.hidden = false
    this.button.setAttribute('aria-expanded', 'true')
    this.styleButton.setAttribute('aria-expanded', 'false')
    const { innerWidth: w, innerHeight: h } = this.scope.window
    const r = this.menu.getBoundingClientRect()
    this.menu.style.left = `${Math.max(8, Math.min(x, w - r.width - 8))}px`
    const top =
      anchorTop !== undefined && y + 4 + r.height > h - 8
        ? Math.max(8, anchorTop - r.height - 10)
        : Math.max(8, Math.min(y + 4, h - r.height - 8))
    this.menu.style.top = `${top}px`
    ;(
      this.buttons().find((b) => b.getAttribute('aria-checked') === 'true') ?? this.buttons()[0]
    )?.focus()
  }

  /** Open the picture style presets popover (shadows, rounded corners, frame border). */
  openStyleMenu(x: number, y: number, current: PictureState, anchorTop?: number): void {
    const doc = this.scope.document
    this.current = current
    const cur = current.style ?? ''
    const head = doc.createElement('div')
    head.className = 'pic-menu-head'
    head.textContent = 'Image style'
    const items = PICTURE_STYLES.map((preset) => {
      const b = doc.createElement('button')
      b.type = 'button'
      b.className = 'pic-menu-opt'
      b.setAttribute('role', 'menuitemradio')
      b.setAttribute('aria-checked', String(cur === preset.id))
      const swatch = doc.createElement('span')
      swatch.className = 'pic-style-swatch'
      if (preset.id) swatch.dataset.picStyle = preset.id
      const txt = doc.createElement('span')
      txt.className = 'pic-menu-txt'
      const t = doc.createElement('span')
      t.className = 'pic-menu-title'
      t.textContent = preset.label
      const d = doc.createElement('span')
      d.className = 'pic-menu-desc'
      d.textContent = preset.desc
      txt.append(t, d)
      b.append(swatch, txt)
      b.addEventListener('click', () => {
        this.closeMenu(true)
        this.onStyle(preset.id || null)
      })
      return b
    })
    this.menu.replaceChildren(head, ...items)
    this.menu.dataset.kind = 'style'
    this.onClose = this.closed
    this.menu.hidden = false
    this.button.setAttribute('aria-expanded', 'false')
    this.styleButton.setAttribute('aria-expanded', 'true')
    const { innerWidth: w, innerHeight: h } = this.scope.window
    const r = this.menu.getBoundingClientRect()
    this.menu.style.left = `${Math.max(8, Math.min(x, w - r.width - 8))}px`
    const top =
      anchorTop !== undefined && y + 4 + r.height > h - 8
        ? Math.max(8, anchorTop - r.height - 10)
        : Math.max(8, Math.min(y + 4, h - r.height - 8))
    this.menu.style.top = `${top}px`
    ;(
      this.buttons().find((b) => b.getAttribute('aria-checked') === 'true') ?? this.buttons()[0]
    )?.focus()
  }

  /** Close the menu; `refocus` puts focus back in the document. */
  closeMenu(refocus: boolean): void {
    if (this.menu.hidden) return
    this.menu.hidden = true
    delete this.menu.dataset.kind
    this.button.setAttribute('aria-expanded', 'false')
    this.styleButton.setAttribute('aria-expanded', 'false')
    const f = this.onClose
    this.onClose = null
    if (refocus) f?.()
  }
}
