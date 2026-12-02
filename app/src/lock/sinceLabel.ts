/**
 * Release numbers from a file written by a newer Hew, as a person reads them.
 * Kept free of imports so the error copy and the viewers can use it.
 */

/** A release number as shown in messages: major.minor ("9.9.0" becomes "9.9"). */
export function sinceLabel(since: string | null | undefined): string | null {
  if (since === undefined || since === null || since === '') return null
  const parts = since.split('.')
  return parts.length >= 2 ? `${parts[0]}.${parts[1]}` : since
}

/** The release a kernel refusal names ("... needs Hew 1.6.0 ..."), as written
 *  (full, with any pre-release suffix, so a refusal can say exactly what to install); null when it names none. */
export function needsHewFrom(message: string): string | null {
  const match = /needs Hew (\d+(?:\.\d+)+(?:-[0-9A-Za-z]+(?:\.[0-9A-Za-z]+)*)?)/i.exec(message)
  return match === null ? null : match[1]
}
