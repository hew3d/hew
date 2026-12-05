/** A refusal a command handler answers with: `throw new HewRefusal(name,
 *  explanation, detail)`. `name` is snake_case and is what the caller
 *  branches on. A plugin window's rejected `hew.background.call` is one
 *  too. */
export class HewRefusal extends Error {
  readonly explanation: string
  readonly detail: unknown
  constructor(name: string, explanation: string, detail?: unknown) {
    super(explanation)
    if (!/^[a-z][a-z0-9_]{0,63}$/.test(name)) {
      throw new TypeError(`HewRefusal: "${String(name).slice(0, 80)}" is not a snake_case refusal name`)
    }
    this.name = name
    this.explanation = String(explanation)
    this.detail = detail === undefined ? null : detail
  }
}
