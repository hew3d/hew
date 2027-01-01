/**
 * Developer mode as the Settings pages show it: the shell's state, and the
 * switch that asks the shell to change it. A "no" in the shell's own question
 * is an answer and not an error; any other refusal goes to `report`.
 */

import { DECLINED, QUIET } from './pluginRows'
import { errorText, logRefusal, toPluginError } from './pluginError'
import { useDevMode } from './pluginPaneState'
import type { PluginInstaller } from './types'

export function useDeveloperMode(inst: PluginInstaller, report: (text: string | null) => void) {
  const { devMode, setDevMode, readDevMode } = useDevMode(inst)

  const switchDevMode = async (on: boolean): Promise<void> => {
    if (inst.setDevMode === undefined) return
    report(null)
    try {
      setDevMode(await inst.setDevMode(on))
    } catch (e) {
      logRefusal(e)
      const refusal = toPluginError(e).refusal
      if (!QUIET.has(refusal) && !DECLINED.has(refusal)) report(errorText(e))
    }
    await readDevMode()
  }

  return { devMode, switchDevMode }
}
