/**
 * importReportLog — the log lines for what an import or open said about the
 * file, so a bug report filed after "Hew couldn't read all of this file"
 * still carries it.
 *
 * The dialog shows the import report and then it is gone; the diagnostic log
 * is what Help ▸ Report Bug sends. Without these lines a file that opened
 * with a warning left no trace at all, and a report about it could not say
 * the file had been read only in part.
 *
 * One line per kind of note, and nothing when the report has none. Each list
 * is capped, and each entry cut short, so a badly damaged file (the reader
 * can note tens of thousands of malformed sections) cannot flood the log.
 */
/* oxlint-disable lingui/no-unlocalized-strings -- diagnostic log lines, English for the maintainer, not UI copy */
import type { ImportReport } from '../io/fileHost'

/** Entries kept from each list. */
const MAX_ENTRIES = 8
/** Characters kept from each entry. */
const MAX_ENTRY_CHARS = 200

function clip(s: string): string {
  // By code point, so a cut never splits a surrogate pair.
  const chars = Array.from(s)
  return chars.length > MAX_ENTRY_CHARS ? `${chars.slice(0, MAX_ENTRY_CHARS).join('')}…` : s
}

function list(label: string, entries: string[]): string {
  const shown = entries.slice(0, MAX_ENTRIES).map(clip).join(' | ')
  const more = entries.length > MAX_ENTRIES ? ` (+${entries.length - MAX_ENTRIES} more)` : ''
  return `${label} (${entries.length}): ${shown}${more}`
}

/**
 * The warning lines for a report, in the order the dialog shows them. Empty
 * for a report with nothing to say.
 */
export function importReportLogNotes(
  report: Pick<ImportReport, 'warnings' | 'incomplete' | 'textures_missing' | 'skipped'>,
): string[] {
  const notes: string[] = []
  if (report.incomplete === true) {
    notes.push('File not taken in whole (read only in part, or not at all); parts of the model may be missing')
  }
  if (report.warnings.length > 0) {
    notes.push(list('Reader warnings', report.warnings))
  }
  if (report.textures_missing.length > 0) {
    notes.push(list('Textures missing', report.textures_missing))
  }
  if (report.skipped.length > 0) {
    notes.push(list('Skipped', report.skipped.map((s) => `${s.name}: ${s.reason}`)))
  }
  return notes
}
