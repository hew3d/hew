/**
 * The new layout's block renderers, one for every block in the list. The page
 * draws each inside the block's `data-settings-item` wrapper; the renderer
 * draws the block's cards, and puts `id` on its root (or on the card that is
 * the block's control).
 */

import type { BlockRenderers, SettingsBlock } from '../settingsList'
import type { SettingsPageActions } from './SettingsPage'
import { LibraryFolderBlock, LibrarySourcesBlock } from './libraryBlocks'
import { AboutBlock, DiagnosticLogBlock, PluginsBlock, UnitsPreviewBlock, UpdateCheckBlock } from './otherBlocks'
import { PreviewFeaturesBlock } from './previewFeaturesBlock'
import { ServerBlock } from './serverBlock'
import { previewBuild } from '../../preview'
import './blockRenderers.css'
import { ShortcutsBlock } from './ShortcutsBlock'
import { SpaceMouseAxesBlock, SpaceMouseButtonsBlock, SpaceMouseMissingBlock } from './spaceMouseBlocks'

export interface BlockProps {
  block: SettingsBlock
  /** `settingDomId(block.id)`. */
  id: string
  /** Closes the page. */
  onClose(): void
  actions: SettingsPageActions
  /** The open sub-page of this page, or null. Only Keyboard shortcuts has
   *  them; the value is a shortcut category id. */
  sub: string | null
  openSub(sub: string | null): void
}

/** Draws nothing: the block has no renderer yet. */
const Undrawn = (_props: BlockProps) => null

export const BLOCK_RENDERERS: BlockRenderers<'new', BlockProps> = {
  'update-check': UpdateCheckBlock,
  'units-preview': UnitsPreviewBlock,
  shortcuts: ShortcutsBlock,
  'spacemouse-missing': SpaceMouseMissingBlock,
  'spacemouse-axes': SpaceMouseAxesBlock,
  'spacemouse-buttons': SpaceMouseButtonsBlock,
  'library-folder': LibraryFolderBlock,
  'library-sources': LibrarySourcesBlock,
  plugins: PluginsBlock,
  server: ServerBlock,
  'diagnostic-log': DiagnosticLogBlock,
  'preview-features': previewBuild ? PreviewFeaturesBlock : Undrawn,
  about: AboutBlock,
}
