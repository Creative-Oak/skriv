/** The PostCSS plugin that scopes the editor's stylesheets to `.skriv-root` (see the .mjs). */
declare function skrivScope(): { postcssPlugin: string; Once(root: unknown): void }
declare namespace skrivScope {
  const postcss: true
}
export default skrivScope
