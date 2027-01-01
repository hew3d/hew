/** The Preview features section of Advanced. English only, like the rest of
 *  the preview copy, and drawn only in a preview build. */

import { PREVIEW_SETTINGS } from '../../preview/copy'
import { usePreviewSwitches } from '../../preview/PreviewPane'
import type { BlockProps } from './blocks'
import { Card, Switch } from './primitives'

export function PreviewFeaturesBlock({ id }: BlockProps) {
  const { features, loftUseUp, setLoftUseUp } = usePreviewSwitches()
  return (
    <div className="hws-stack" id={id}>
      <p className="hws-intro">{PREVIEW_SETTINGS.intro}</p>
      {features.map((f) => (
        <Card
          key={f.id}
          icon="flask"
          inline
          title={f.name}
          titleId={`preview-switch-${f.id}-label`}
          description={f.pending ? `${f.state} ${PREVIEW_SETTINGS.pending(f.on)}` : f.state}
          control={
            <Switch
              id={`preview-switch-${f.id}`}
              data-preview-switch={f.id}
              data-settings-part={f.id}
              checked={f.on}
              onChange={f.set}
              labelledBy={`preview-switch-${f.id}-label`}
            />
          }
        />
      ))}
      <Card
        icon="flask"
        inline
        title={PREVIEW_SETTINGS.loftUseUp.label}
        titleId="preview-loft-use-up-label"
        description={PREVIEW_SETTINGS.loftUseUp.note}
        control={
          <Switch
            id="preview-loft-use-up"
            data-settings-part="loft-use-up"
            checked={loftUseUp}
            onChange={setLoftUseUp}
            labelledBy="preview-loft-use-up-label"
          />
        }
      />
    </div>
  )
}
