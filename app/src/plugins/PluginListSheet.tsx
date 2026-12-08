/* oxlint-disable lingui/no-unlocalized-strings -- a re-export; no words. */
/**
 * The plugin list sheet of Shop Mode (docs/design/plugins/impl/M5-PLAN.md
 * D43). The component is `shop/ListSheet.tsx`, drawn on `shop/Sheet.tsx`: it
 * sits among the code every build carries because Shop's own window may
 * import nothing of `plugins/` (the preview wall), and it is reached only
 * through a store this folder hands over. This is its name here.
 */
export { ListSheet as PluginListSheet } from '../shop/ListSheet'
export type { ListSheetProps as PluginListSheetProps } from '../shop/ListSheet'
