/**
 * retypeWindow — the shared engine behind "type the size after the click".
 *
 * SketchUp's idiom: draw a shape roughly, then type its exact measurement
 * and it redraws — as often as you like, until the next action. Every tool
 * that takes a typed measurement BEFORE its committing click offers the
 * same entry AFTER it through one of these windows: the draw tools
 * (Rectangle's `W,D`, Circle's and Polygon's radius, Arc's bulge, Line's
 * segment length) and the modify tools (Push/Pull's and Offset's distance,
 * Move's distance, Rotate's angle, Scale's factor or dimension). The tool
 * owns its buffer and grammar; this class owns the part
 * that must be identical everywhere — the record of what was just
 * committed and the guarded undo → re-commit → restore cycle:
 *
 * - `arm(spec)` remembers the committed geometry (`spec`, tool-defined)
 *   together with the document's HISTORY GENERATION right after the commit
 *   — the undo-stack identity that proves a later `scene_undo()` retracts
 *   exactly this commit. A content hash could not stand in (MoveTool's
 *   array window is the precedent — see its `arrayHot` doc): a net-zero
 *   pair of edits restores the hash while burying the commit two entries
 *   deep, and a view-state toggle changes it without invalidating anything.
 * - `apply(...)`: if the generation still matches, ONE `scene_undo()`
 *   retracts the commit and `recommit(spec)` lays the new geometry down
 *   through the tool's ordinary commit path, so the result is exactly what
 *   a click at the new size would have produced, and one undo step. If the
 *   generation moved, the window is over ('stale') and nothing is touched.
 * - A REFUSED re-commit is rolled back so a bad size never loses the shape
 *   that was there. Two cases, told apart by the generation: the refusal
 *   recorded nothing (a face split is one atomic op; a gesture whose first
 *   segment was refused) → `scene_redo()` restores the original
 *   bit-for-bit. The refusal recorded a PARTIAL step (a multi-segment
 *   gesture that got some segments in — `sketch_end_gesture` pushes
 *   whatever changed, and any new step clears the redo stack) → undo that
 *   partial step, then `restore(spec)` redraws the ORIGINAL geometry as a
 *   fresh commit, since there is nothing left to redo.
 * - After either outcome the window stays open, re-stamped, so another
 *   size can be typed; only a failure to restore at all closes it.
 *
 * The window closes on any pointer action, Escape, tool switch (tools are
 * recreated per activation), `cancel()`, and the host's
 * `disarmActivePostCommitWindow` (explicit undo/redo/delete) — each tool
 * routes those through `close()`. The "first gesture on a fresh sketch
 * folds the sketch's creation into that step" contract (wasm-api
 * `sketch_begin_gesture`) is what makes one undo exactly the shape even on
 * a brand-new plane.
 */

/** What an undo step says it touched (`DocChangeJs`; optional so a scene
 *  that reports nothing still satisfies `RetypeScene`). */
interface UndoneStep {
  free(): void
  objects_touched?(): Iterable<bigint>
  sketches_touched?(): Iterable<bigint>
}

/** The Objects and sketches the window's own undo changed. */
export interface RetypeTouched {
  objects: bigint[]
  sketches: bigint[]
}

export interface RetypeScene {
  history_generation(): bigint
  scene_undo(): UndoneStep
  scene_redo(): { free(): void }
  /** Undo-stack depth: the NET step count. The generation counts every
   *  push, so a bracketed gesture (its inner edits drained into one
   *  compound step) moves it by more than one; the depth moves by one. */
  undo_depth?(): number
}

/** A position in the undo history, see `RetypeWindow.mark`. */
export interface RetypeMark {
  gen: bigint
  depth: number | null
}

export type RetypeOutcome = 'ok' | 'stale' | 'failed' | 'closed'

/** A history step a window takes that no commit or Undo reports: the commit
 *  was `retracted` with nothing in its place, or a refused re-commit was
 *  rolled back and the original is `restored`. */
export type RetypeStep = 'retracted' | 'restored'

const stepListeners = new Set<(step: RetypeStep) => void>()

/** Hear of every window's `RetypeStep`s; returns the unsubscribe. */
export function subscribeRetypeSteps(listener: (step: RetypeStep) => void): () => void {
  stepListeners.add(listener)
  return () => { stepListeners.delete(listener) }
}

const stepTaken = (step: RetypeStep): void => stepListeners.forEach((listener) => listener(step))

/** `open`: a commit can be retyped. `ended`: the window is over but the tool
 *  still takes typed keys and shows them blocked (lost-actions D35, D39).
 *  `none`: nothing. */
export type RetypeStatus = 'open' | 'ended' | 'none'

/** Whether a key edits a typed-entry buffer: digits, `-` and `.`. */
export function isTypedEntryKey(key: string): boolean {
  return (key >= '0' && key <= '9') || key === '-' || key === '.' || key === ','
}

/**
 * The ended state and its buffer, without a window behind it: what a
 * `RetypeWindow` uses inside and what the array windows in Move and Rotate
 * use in place of their stale toasts (D35). `arm` opens it, `end` ends it,
 * `endedKey` edits the text the box shows blocked.
 */
/** The two key predicates an owner gives the ended state (Q1): `opener` is
 *  taken with an empty buffer, `buffer` only while the buffer holds text.
 *  The defaults are digits, `-` and `.`, and no letters. */
export interface EndedKeys {
  opener?: (key: string) => boolean
  buffer?: (key: string) => boolean
}

export class EndedEntry {
  private state: RetypeStatus = 'none'
  private text = ''
  private readonly opener: (key: string) => boolean
  private readonly bufferKey: (key: string) => boolean

  constructor(keys: EndedKeys = {}) {
    this.opener = keys.opener ?? isTypedEntryKey
    this.bufferKey = keys.buffer ?? isTypedEntryKey
  }

  status(): RetypeStatus {
    return this.state
  }

  /** Open it: clears the ended buffer. */
  arm(): void {
    this.state = 'open'
    this.text = ''
  }

  /** open -> ended; the others are left as they are. */
  end(): void {
    if (this.state === 'open') this.state = 'ended'
  }

  /** Any state -> none, buffer cleared. */
  reset(): void {
    this.state = 'none'
    this.text = ''
  }

  /** True for what the open window took (Q1): the opener keys, and while the
   *  buffer is non-empty the owner's buffer keys, Backspace, Delete, Enter
   *  and Escape. Space never. */
  endedCaptures(key: string): boolean {
    if (this.state !== 'ended' || key === ' ') return false
    if (this.text === '') return this.opener(key)
    return key === 'Backspace' || key === 'Delete' || key === 'Enter' || key === 'Escape' || this.bufferKey(key)
  }

  /** Edit the ended buffer; returns the text to show, or null when empty.
   *  Enter changes nothing. Escape clears it and leaves `none`. A key that
   *  is not captured changes nothing. */
  endedKey(key: string): string | null {
    if (this.state !== 'ended') return null
    if (this.endedCaptures(key)) {
      if (key === 'Escape') {
        this.reset()
        return null
      }
      if (key === 'Backspace' || key === 'Delete') this.text = this.text.slice(0, -1)
      else if (key !== 'Enter') this.text += key
    }
    return this.text === '' ? null : this.text
  }
}

export class RetypeWindow<Spec> {
  private hot: { spec: Spec; historyGen: string; entries: number; depth: number | null } | null = null
  /** The ended state and buffer; `hot` is non-null exactly while it is open. */
  private readonly entry: EndedEntry
  /** Depth of `ownWrite` calls in progress. */
  private writing = 0

  /** `holds`: the tool holds commits that record nothing (Line, see
   *  `armHeld`), so a re-commit or restore that records nothing leaves the
   *  window with zero entries. Without it, such a re-commit counts one. */
  constructor(
    private readonly scene: RetypeScene,
    keys: EndedKeys = {},
    private readonly holds = false,
    /** Told what the window's own undo touched, once the new geometry is
     *  down: the re-commit reports only what it changed itself, so without
     *  this the retracted shape can stay on screen. */
    private readonly onUndone: ((touched: RetypeTouched) => void) | null = null,
  ) {
    this.entry = new EndedEntry(keys)
  }

  status(): RetypeStatus {
    return this.hot !== null ? 'open' : this.entry.status() === 'ended' ? 'ended' : 'none'
  }

  /** Open, and the generation moved since it was stamped. False while the
   *  tool's own write runs (`ownWrite`). */
  isStale(): boolean {
    return this.hot !== null && this.writing === 0 && this.moved(this.hot)
  }

  /** Open and stale -> ended. True if it changed. */
  check(): boolean {
    if (!this.isStale()) return false
    this.end()
    return true
  }

  /** open -> ended (the host disarms); the other states are left as they are. */
  end(): void {
    if (this.hot === null) return
    this.hot = null
    this.entry.end()
  }

  /** Any state -> none: the tool's own press, Escape. Clears the ended buffer. */
  reset(): void {
    this.hot = null
    this.entry.reset()
  }

  /** Run the tool's own commit or re-arm: `check()` is false while it runs, so
   *  a refresh the write causes cannot end the window (D36). */
  ownWrite<T>(fn: () => T): T {
    this.writing += 1
    try {
      return fn()
    } finally {
      this.writing -= 1
    }
  }

  endedCaptures(key: string): boolean {
    return this.hot === null && this.entry.endedCaptures(key)
  }

  endedKey(key: string): string | null {
    return this.hot === null ? this.entry.endedKey(key) : null
  }

  /** The committed geometry the window would retype, or null when closed. */
  get spec(): Spec | null {
    return this.hot === null ? null : this.hot.spec
  }

  get isOpen(): boolean {
    return this.hot !== null
  }

  /** Open, and nothing recorded since it was (re)armed: an `apply` now
   *  would act rather than report 'stale'. Anything judged against the
   *  committed state (a verdict on the typed size) holds only while this
   *  is true. */
  get isCurrent(): boolean {
    return this.hot !== null && this.gen() === this.hot.historyGen
  }

  /** Open (or re-open) the window on geometry that just committed.
   *  `entries` is how many history steps that commit recorded (a Move or
   *  Rotate copy of mixed sketch + object sources records more than one) —
   *  how many undos retract it. Prefer `armFrom` when the generation before
   *  the commit is at hand: it never arms a commit that recorded nothing. */
  arm(spec: Spec, entries = 1): void {
    this.hot = { spec, historyGen: this.gen(), entries: Math.max(1, entries), depth: this.depth() }
    this.entry.arm()
  }

  /** The history position just before a commit: what a draw tool hands to
   *  `armRecorded` afterwards. */
  mark(): RetypeMark {
    return { gen: this.genN(), depth: this.depth() }
  }

  /** `arm` with the entry count measured as the generation delta since
   *  `genBefore` (read just before the commit) — every recorded action moves
   *  the generation by one, so the delta IS the step count. A delta of zero
   *  means the commit recorded no history step (a draft that changed nothing,
   *  such as a shape drawn over identical geometry): there is nothing a
   *  retype could undo, so the window is closed rather than armed. Arming it
   *  would make `apply` undo whatever step came before. */
  armFrom(spec: Spec, genBefore: bigint): void {
    const entries = Number(this.genN() - genBefore)
    if (entries < 1) {
      this.reset()
      return
    }
    this.arm(spec, entries)
  }

  /**
   * `arm` for a draw commit, which records ONE net step however many edits
   * the generation counted (a draft drains into a single entry): the window
   * opens only if the commit recorded something. A commit that recorded
   * nothing (a draft over geometry that already exists, which the kernel
   * treats as a no-op) leaves the window closed, because arming it would
   * make `apply` undo whatever step came BEFORE it. The entry count is the
   * undo-depth delta (at least one) when the scene reports a depth.
   */
  armRecorded(spec: Spec, before: RetypeMark): void {
    if (this.genN() === before.gen) {
      this.reset()
      return
    }
    const d = this.depth()
    const entries = d !== null && before.depth !== null ? d - before.depth : 1
    this.arm(spec, Math.max(1, entries))
  }

  /**
   * Open the window on a commit that recorded NO history step and is still
   * retypeable: a Line segment held for its chain's twin (duplicate-draw-twin
   * D6). The window carries zero entries, so `apply` undoes nothing and only
   * re-commits; after a re-commit it counts the real steps. It goes stale as
   * soon as anything records after arming, like any other window.
   */
  armHeld(spec: Spec): void {
    this.hot = { spec, historyGen: this.gen(), entries: 0, depth: this.depth() }
    this.entry.arm()
  }

  close(): void {
    this.reset()
  }

  /**
   * Retract the committed steps without re-committing anything — the retype
   * that asks for "no change" (a Scale factor of 1). Same generation guard
   * as `apply`; the window closes either way, since nothing is left to
   * retype. Returns 'ok' when the steps were undone, 'stale' when the
   * generation had moved (nothing touched), 'closed' when no window was open.
   */
  retract(): RetypeOutcome {
    const hot = this.hot
    if (hot === null) return 'closed'
    this.hot = null
    if (this.moved(hot)) {
      this.entry.end()
      return 'stale'
    }
    this.entry.reset()
    this.ownWrite(() => {
      this.undoSteps(hot.entries)
      this.reportUndone()
    })
    stepTaken('retracted')
    return 'ok'
  }

  /**
   * Retype: guarded undo, re-commit, rollback on refusal (see the module
   * doc). `recommit` lays the NEW geometry down and returns whether the
   * kernel accepted it (the tool's commit helpers toast a refusal
   * themselves); `restore` lays the ORIGINAL geometry down the same way;
   * `next` is the spec to remember on success (typically the old one with
   * the new far point / rim / endpoint).
   */
  apply(
    recommit: (spec: Spec) => boolean,
    restore: (spec: Spec) => boolean,
    next: (spec: Spec) => Spec,
  ): RetypeOutcome {
    const hot = this.hot
    if (hot === null) return 'closed'
    if (this.moved(hot)) {
      // Over, but the tool puts the typed text back into the ended buffer (D41).
      this.end()
      return 'stale'
    }
    return this.ownWrite(() => {
      const outcome = this.applyOpen(hot, recommit, restore, next)
      this.reportUndone()
      return outcome
    })
  }

  /** What the current apply's undos touched, until `reportUndone`. */
  private undone: { objects: Set<bigint>; sketches: Set<bigint> } = { objects: new Set(), sketches: new Set() }

  private undoSteps(count: number): void {
    for (let i = 0; i < count; i += 1) {
      const step = this.scene.scene_undo()
      try {
        for (const o of step.objects_touched?.() ?? []) this.undone.objects.add(o)
        for (const s of step.sketches_touched?.() ?? []) this.undone.sketches.add(s)
      } finally {
        step.free()
      }
    }
  }

  private reportUndone(): void {
    const { objects, sketches } = this.undone
    this.undone = { objects: new Set(), sketches: new Set() }
    if (objects.size > 0 || sketches.size > 0) {
      this.onUndone?.({ objects: [...objects], sketches: [...sketches] })
    }
  }

  private applyOpen(
    hot: { spec: Spec; historyGen: string; entries: number; depth: number | null },
    recommit: (spec: Spec) => boolean,
    restore: (spec: Spec) => boolean,
    next: (spec: Spec) => Spec,
  ): RetypeOutcome {
    this.undoSteps(hot.entries)
    const genAfterUndo = this.genN()
    const depthAfterUndo = this.depth()
    if (recommit(hot.spec)) {
      // Entries the commit left on the undo stack, counted by depth (a
      // bracketed gesture is one step however many edits it drained).
      // A re-commit that recorded nothing leaves zero entries, so the next
      // retype undoes no step it did not make.
      const entries = this.entriesFor(hot.entries, depthAfterUndo, genAfterUndo)
      this.hot = { spec: next(hot.spec), historyGen: this.gen(), entries, depth: this.depth() }
      return 'ok'
    }
    try {
      // Generation moved = something was recorded: the redo stack is gone,
      // so redo is only valid when the generation did not move at all (a
      // refused bracketed gesture aborts back to exactly the state it
      // opened on, generation included).
      const churned = this.genN() !== genAfterUndo
      const recorded = this.stepsSince(depthAfterUndo, genAfterUndo)
      let entries = hot.entries
      if (!churned) {
        for (let i = 0; i < hot.entries; i += 1) this.scene.scene_redo().free()
      } else {
        this.undoSteps(recorded)
        const genBeforeRestore = this.genN()
        const depthBeforeRestore = this.depth()
        if (!restore(hot.spec)) {
          this.hot = null
          return 'failed'
        }
        entries = this.entriesFor(hot.entries, depthBeforeRestore, genBeforeRestore)
      }
      this.hot = { spec: hot.spec, historyGen: this.gen(), entries, depth: this.depth() }
      stepTaken('restored')
    } catch {
      this.hot = null
    }
    return 'failed'
  }

  /** Entries a window keeps after the re-commit or restore that followed
   *  `depthBefore` and `genBefore`: zero when nothing was recorded. A write
   *  that moved the generation but not the depth counts one, unless the
   *  window was held or its tool holds (`holds`). */
  private entriesFor(before: number, depthBefore: number | null, genBefore: bigint): number {
    if (this.genN() === genBefore) return 0
    const steps = this.stepsSince(depthBefore, genBefore)
    if (steps === 0 && (before === 0 || this.holds)) return 0
    return Math.max(1, steps)
  }

  /** The undo history is no longer exactly as the commit left it: the
   *  generation moved, or the undo depth differs. The depth is the second
   *  guard that a retype can never undo a step it did not make. */
  private moved(hot: { historyGen: string; depth: number | null }): boolean {
    if (this.gen() !== hot.historyGen) return true
    const d = this.depth()
    return d !== null && hot.depth !== null && d !== hot.depth
  }

  private depth(): number | null {
    return typeof this.scene.undo_depth === 'function' ? this.scene.undo_depth() : null
  }

  /** Net undo steps recorded since `depthBefore` (falling back to the
   *  generation delta for a scene without a depth). */
  private stepsSince(depthBefore: number | null, genBefore: bigint): number {
    const d = this.depth()
    if (d !== null && depthBefore !== null) return Math.max(0, d - depthBefore)
    return Number(this.genN() - genBefore)
  }

  private gen(): string {
    return this.scene.history_generation().toString()
  }

  private genN(): bigint {
    return this.scene.history_generation()
  }
}

/**
 * The shared capture policy for an IDLE tool with an open window (see
 * Tool.capturesKey): a digit (or a leading `-`/`.`) always opens the entry
 * — the SketchUp reflex is to type the size straight after the click — and
 * once something is in
 * the buffer the rest of the tool's own grammar (`isBufferKey`) and Enter
 * follow. With the buffer EMPTY every letter keeps its global meaning, so
 * `m`/`c`/`p`/`f` still switch tools right after a shape; Space always
 * resets to Select, buffer or not.
 */
export function idleRetypeCapturesKey(
  key: string,
  buffer: string,
  isBufferKey: (key: string) => boolean,
): boolean {
  // A digit, a leading minus (a flipped value), or a leading point opens it.
  if ((key >= '0' && key <= '9') || key === '-' || key === '.' || key === ',') return true
  if (buffer === '') return false
  // Space is NEVER taken while idle: it is the global reset-to-Select, and
  // the tool switch it triggers closes the window quietly (MoveTool's array
  // window pinned this contract first). Feet-and-inches still type as 5'3".
  if (key === ' ') return false
  return key === 'Enter' || isBufferKey(key)
}
