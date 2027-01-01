/**
 * The Library's 3D view: the React wrapper around `ModelViewer`
 * (docs/design/model-viewer.md D31, D32). It draws the header (the item's
 * name and "Back to Library"), owns the viewer for as long as it is mounted,
 * and passes the app's live settings in: theme, length unit and precision,
 * language (D28, D29) and Realistic Materials. The viewer itself reads none
 * of them.
 *
 * It runs the viewer kernel, never the app's (D18), and shows the bytes it
 * was opened with whatever happens to the item in the store afterwards.
 */

import { useEffect, useImperativeHandle, useMemo, useReducer, useRef, type Ref } from 'react'
import { t } from '@lingui/core/macro'
import { Trans, useLingui } from '@lingui/react/macro'
import { readoutLocale } from '../settings/decimalMark'
import { friendlyErrorText } from '../kernelErrors'
import { entityLabel } from '../panels/treeModel'
import { getLengthUnit, getPrecision, subscribe as subscribeUnits } from '../settings/units'
import { currentRealisticMaterials, subscribeRealisticMaterials } from '../settings/view'
import { readAppliedTheme } from '../theme/applyTheme'
import { ModelViewer, type ViewerLength, type ViewerStrings } from './ModelViewer'

/** What the hosting dialog asks of the open viewer. */
export interface LibraryViewerHandle {
  /** Leaves one level if the viewer is inside a group or component, and says
   *  whether it did; false means the Escape is the dialog's, to close it. */
  handleEscape(): boolean
}

export interface LibraryViewerProps {
  itemName: string
  /** The item's bytes, read when the Library listed it. */
  bytes: Uint8Array
  onBack(): void
  ref?: Ref<LibraryViewerHandle>
}

function currentLength(): ViewerLength {
  const format = getLengthUnit()
  return { format, precision: getPrecision(format), locale: readoutLocale() }
}

/** The viewer's words in the active language. The newer-version text is the
 *  one the app already shows for such a file (D27). */
function viewerStrings(): ViewerStrings {
  return {
    viewerLabel: t`3D view`,
    loading: t`Loading…`,
    empty: t`Nothing to show`,
    xray: t`X-ray`,
    fit: t({ context: 'viewer button', comment: 'Button in the 3D viewer: frame the whole model', message: 'Fit' }),
    back: t({ context: 'viewer button', comment: 'Button in the 3D viewer: leave the group or component; its name follows', message: 'Back' }),
    retry: t`Try again`,
    errorFetch: t`This model couldn't be loaded.`,
    errorNotHew: t`This isn't a Hew file.`,
    // oxlint-disable-next-line lingui/no-unlocalized-strings -- a kernel error code, not copy
    errorNewer: friendlyErrorText(new Error('UnsupportedVersion: newer file')),
    // oxlint-disable-next-line lingui/no-unlocalized-strings -- a kernel error code, not copy
    errorNewerAt: (needsHew) => friendlyErrorText(new Error(`UnsupportedVersion: needs Hew ${needsHew}`)),
    errorDamaged: t`This file is damaged and can't be shown.`,
    errorTooLarge: t`This model is too large to show here.`,
    errorWebgl: t`3D isn't available in this browser.`,
    unnamed: entityLabel,
  }
}

export function LibraryViewer({ itemName, bytes, onBack, ref }: LibraryViewerProps) {
  const { i18n } = useLingui()
  const stageRef = useRef<HTMLDivElement>(null)
  const viewerRef = useRef<ModelViewer | null>(null)
  // A unit or precision change, here or in another window.
  const [lengthRevision, bumpLength] = useReducer((n: number) => n + 1, 0)
  const locale = i18n.locale
  // eslint-disable-next-line react-hooks/exhaustive-deps -- the locale is what changes the words
  const strings = useMemo(viewerStrings, [locale])

  useImperativeHandle(ref, () => ({ handleEscape: () => viewerRef.current?.handleEscape() ?? false }), [])

  // One viewer for as long as these bytes are shown; disposing it frees the
  // kernel scene and the WebGL context.
  useEffect(() => {
    const stage = stageRef.current
    if (stage === null) return
    const viewer = new ModelViewer({
      container: stage,
      strings: viewerStrings(),
      theme: readAppliedTheme(),
      length: currentLength(),
      realisticMaterials: currentRealisticMaterials(),
    })
    viewerRef.current = viewer
    // The button that opened this is hidden now; keys start in the viewer.
    viewer.focus()
    void viewer.load(bytes)
    return () => {
      viewerRef.current = null
      viewer.dispose()
    }
  }, [bytes])

  // The theme as applied to the document: it follows the Theme setting and,
  // under Auto, the system, which the setting's own subscription does not.
  useEffect(() => {
    const follow = () => viewerRef.current?.setTheme(readAppliedTheme())
    const observer = new MutationObserver(follow)
    observer.observe(document.documentElement, { attributes: true, attributeFilter: ['data-theme'] })
    follow()
    return () => observer.disconnect()
  }, [])

  useEffect(() => subscribeUnits(() => bumpLength()), [])

  // Toggled here or in another window.
  useEffect(
    () => subscribeRealisticMaterials(() => viewerRef.current?.setRealisticMaterials(currentRealisticMaterials())),
    [],
  )

  useEffect(() => {
    viewerRef.current?.setStrings(strings)
  }, [strings])

  useEffect(() => {
    viewerRef.current?.setLength(currentLength())
  }, [lengthRevision, locale])

  return (
    <div className="hwlib__viewer">
      <div className="hwlib__viewer-bar">
        <button type="button" className="hwlib__btn-secondary hwlib__viewer-back" onClick={onBack}>
          <Trans>Back to Library</Trans>
        </button>
        <h2 className="hwlib__viewer-name">{itemName}</h2>
      </div>
      <div className="hwlib__viewer-stage" ref={stageRef} />
    </div>
  )
}
