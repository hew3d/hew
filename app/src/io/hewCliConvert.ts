/**
 * The command that converts a SketchUp file to `.hew` with `hew-cli`, for a
 * file too large for the app: `hew-cli` is a native program, so it is not
 * held to the 4 GB the app's kernel can address. The command is run from the
 * folder that holds the file.
 *
 * Paths are those of the desktop app's installs (docs/API_GUIDE.md "Install
 * hew-cli"): inside the app bundle on macOS, and by default under
 * `%LOCALAPPDATA%\Hew` on Windows. On Linux the command is the bare name,
 * which the `.deb`/`.rpm` installs put on PATH; the Flatpak and AppImage
 * versions do not, and the guide says what to run there.
 */
export interface HewCliConvert {
  command: string
  /** False when the file's name cannot be written safely for this shell:
   *  the command then reads `model.skp`, and the file has to be renamed. */
  namesFile: boolean
}

/** Control characters and unpaired surrogates, which cannot be typed or
 *  pasted into a command line as they are. */
const UNTYPABLE = /[\p{Cc}\p{Cs}]/u

/** The only characters a name may have to be written out on Windows. The
 *  line is shown for Command Prompt but may be pasted into PowerShell, which
 *  expands `$( )` and backticks inside double quotes and lets typographic
 *  double quotes close them, while Command Prompt expands `%NAME%` there. The
 *  characters past the basic set (single quotes, the right single quotation
 *  mark, `& , ; + = # @`) are literal inside double quotes in both shells.
 *  An allowlist leaves neither shell anything to read in a hostile name. */
const SAFE_ON_WINDOWS = /^[\p{L}\p{Nd} ._()'’&,;+=#@-]*$/u

/* oxlint-disable lingui/no-unlocalized-strings -- a shell command, typed as written in every language */

/** `text` as one word of a POSIX shell: nothing is special inside single
 *  quotes, and a single quote is written outside them. */
function posixWord(text: string): string {
  return `'${text.replace(/'/g, String.raw`'\''`)}'`
}

/** `text` as one argument typed at Command Prompt. A quote inside (the
 *  parameters have them) is doubled, not backslash-escaped: Command Prompt
 *  counts every quote, so doubling keeps the rest of the text inside its
 *  quotes, and `hew-cli` reads the pair as one quote. */
function cmdWord(text: string): string {
  return `"${text.replace(/"/g, '""')}"`
}

export function hewCliConvertCommand(fileName: string, on: { isMac: boolean; isWindows: boolean }): HewCliConvert {
  const namesFile = on.isWindows ? SAFE_ON_WINDOWS.test(fileName) : !UNTYPABLE.test(fileName)
  const input = namesFile ? fileName : 'model.skp'
  const params = JSON.stringify({ path: `${input.replace(/\.skp$/i, '')}.hew` })
  const program = on.isWindows
    ? String.raw`"%LOCALAPPDATA%\Hew\hew-cli.exe"`
    : on.isMac
      ? '/Applications/Hew.app/Contents/MacOS/hew-cli'
      : 'hew-cli'
  const word = on.isWindows ? cmdWord : posixWord
  return { command: `${program} dispatch hew.doc.save ${word(params)} --file ${word(input)}`, namesFile }
}
/* oxlint-enable lingui/no-unlocalized-strings */
