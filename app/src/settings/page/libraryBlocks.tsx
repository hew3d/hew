/** The Library page's blocks: the folder, and the way to Sources. */

import { useLingui as useRedrawOnLocale } from '@lingui/react'
import { useLingui } from '@lingui/react/macro'
import { LibraryNotCopied } from '../../panels/library/LibraryNotCopied'
import { LibrarySettingUnreadable } from '../../panels/library/LibrarySettingUnreadable'
import { useLibraryFolder, useLibraryFolderNote } from '../libraryFolder'
import { SettingText } from '../SettingText'
import type { BlockProps } from './blocks'
import { Button, Card, ClickCard, TextBox } from './primitives'

export function LibraryFolderBlock({ block, id }: BlockProps) {
  const { t } = useLingui()
  const folder = useLibraryFolder()
  const { available, canChoose, path, webMode, settingUnreadable } = folder
  const note = useLibraryFolderNote(folder)
  const titleId = `${id}-label`
  return (
    <Card
      id={id}
      icon="folder"
      title={<SettingText text={block.label} />}
      titleId={titleId}
      control={
        <>
          <Button data-settings-part="change" disabled={!available || !canChoose} onClick={() => void folder.choose()}>
            {t`Change…`}
          </Button>
          {/* The way back from a chosen folder; web stores only. */}
          {webMode !== null && (
            <Button data-settings-part="use-browser-storage" disabled={webMode === 'browser'} onClick={folder.useBrowserStorage}>
              {t`Use browser storage`}
            </Button>
          )}
        </>
      }
      extra={
        <div className="hws-notices">
          {settingUnreadable && <LibrarySettingUnreadable />}
          <LibraryNotCopied />
        </div>
      }
    >
      <TextBox
        id="settings-library-folder-path"
        data-settings-part="folder"
        className="hws-path"
        readOnly
        aria-labelledby={titleId}
        value={available ? (path ?? '') : ''}
        placeholder={available ? '…' : t`Not available`}
        title={path ?? undefined}
      />
      {note !== null && <span className="hws-note">{note}</span>}
    </Card>
  )
}

export function LibrarySourcesBlock({ block, id, onClose, actions }: BlockProps) {
  // Redraws the labels when the language changes.
  useRedrawOnLocale()
  return (
    <ClickCard
      id={id}
      icon="sources"
      title={<SettingText text={block.label} />}
      description={block.description === undefined ? undefined : <SettingText text={block.description} />}
      onClick={() => {
        onClose()
        actions.openLibrary()
      }}
    />
  )
}
