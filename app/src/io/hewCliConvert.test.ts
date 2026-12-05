import { execFileSync } from 'node:child_process'
import { chmodSync, existsSync, mkdtempSync, rmSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { delimiter, join } from 'node:path'
import { afterAll, beforeAll, describe, expect, it } from 'vitest'
import { hewCliConvertCommand } from './hewCliConvert'

const LINUX = { isMac: false, isWindows: false }
const MAC = { isMac: true, isWindows: false }
const WINDOWS = { isMac: false, isWindows: true }

/** Names a user's file can plausibly have, and what a POSIX shell would do
 *  to them unquoted. */
const AWKWARD = [
  'House.skp',
  'Theater.SKP',
  "Kurt's shed.skp",
  "''.skp",
  'Cost $HOME $(echo no) `echo no`.skp',
  'two  spaces & (more); #1 *?.skp',
  'say "hi".skp',
  String.raw`back\slash \' \" \n.skp`,
  'Café 東京 – Gerät.skp',
  'wow! 100% <a|b> ^.skp',
  '-leading dash.skp',
]

/** Names written to run something: each would, if any part of it reached the
 *  shell unquoted, leave a file called `pwned` behind. */
const HOSTILE = [
  '$(touch pwned).skp',
  '`touch pwned`.skp',
  "'; touch pwned; '.skp",
  '"; touch pwned; ".skp',
  '\u201c; touch pwned; \u201d \u201e.skp',
  '\u2018$(touch pwned)\u2019 \u201a\u201b.skp',
  '& touch pwned & | touch pwned.skp',
]

describe.skipIf(process.platform === 'win32')('hewCliConvertCommand run by sh', () => {
  let bin = ''
  beforeAll(() => {
    bin = mkdtempSync(join(tmpdir(), 'hew-cli-argv-'))
    // A stand-in that prints each argument it was given, NUL-terminated.
    writeFileSync(join(bin, 'hew-cli'), '#!/bin/sh\nfor a in "$@"; do printf \'%s\\000\' "$a"; done\n')
    chmodSync(join(bin, 'hew-cli'), 0o755)
  })
  afterAll(() => rmSync(bin, { recursive: true, force: true }))

  it.each([...AWKWARD, ...HOSTILE])('passes %j through unchanged and runs nothing in it', (name) => {
    const { command, namesFile } = hewCliConvertCommand(name, LINUX)
    expect(namesFile).toBe(true)
    const out = execFileSync('sh', ['-c', command], { cwd: bin, env: { ...process.env, PATH: `${bin}${delimiter}${process.env.PATH ?? ''}` } })
    const argv = out.toString('utf8').split('\0').slice(0, -1)
    expect(argv).toHaveLength(5)
    expect(argv.slice(0, 2)).toEqual(['dispatch', 'hew.doc.save'])
    expect(JSON.parse(argv[2]!)).toEqual({ path: `${name.slice(0, -4)}.hew` })
    expect(argv.slice(3)).toEqual(['--file', name])
    expect(existsSync(join(bin, 'pwned'))).toBe(false)
  })
})

describe('hewCliConvertCommand', () => {
  it('puts the file’s own name in the command, keeping its case, and writes .hew', () => {
    expect(hewCliConvertCommand('Theater.SKP', LINUX)).toEqual({
      command: `hew-cli dispatch hew.doc.save '{"path":"Theater.hew"}' --file 'Theater.SKP'`,
      namesFile: true,
    })
  })

  it('names the copy inside the app bundle on macOS, where it is not on PATH', () => {
    expect(hewCliConvertCommand("Kurt's shed.skp", MAC).command).toBe(
      String.raw`/Applications/Hew.app/Contents/MacOS/hew-cli dispatch hew.doc.save '{"path":"Kurt'\''s shed.hew"}' --file 'Kurt'\''s shed.skp'`,
    )
  })

  it('quotes for Command Prompt and names the default per-user install on Windows', () => {
    expect(hewCliConvertCommand('Café 東京 (v2)_final-1.SKP', WINDOWS)).toEqual({
      command: String.raw`"%LOCALAPPDATA%\Hew\hew-cli.exe" dispatch hew.doc.save "{""path"":""Café 東京 (v2)_final-1.hew""}" --file "Café 東京 (v2)_final-1.SKP"`,
      namesFile: true,
    })
  })

  // The line may be pasted into PowerShell, which expands `$( )` and
  // backticks inside double quotes and takes typographic double quotes as
  // closing them; Command Prompt expands %NAME% even inside quotes. Only
  // names made of characters neither shell reads are written out, and the
  // characters both read as literal inside double quotes (see the list below)
  // are written out too.
  it.each([
    '$(calc).skp',
    'a`nb.skp',
    '\u201c; calc; \u201d.skp',
    'low \u201e quote.skp',
    'cost $5.skp',
    '%TEMP% plan.skp',
    '100%.skp',
    'wow!.skp',
    'a^b.skp',
    'a\u2013b.skp',
    'non\u00a0breaking.skp',
    'say "hi".skp',
    String.raw`a\b.skp`,
    'two\nlines.skp',
  ])('falls back to a placeholder on Windows for %j', (name) => {
    expect(hewCliConvertCommand(name, WINDOWS)).toEqual({
      command: String.raw`"%LOCALAPPDATA%\Hew\hew-cli.exe" dispatch hew.doc.save "{""path"":""model.hew""}" --file "model.skp"`,
      namesFile: false,
    })
  })

  // Written out on Windows: a single quote, the right single quotation mark,
  // ampersand, comma, semicolon, plus, equals, hash and at sign are literal
  // inside double quotes in both Command Prompt and PowerShell, and a leading
  // dash was always allowed.
  it.each([
    "Kurt's shed.skp",
    'curly ’ apostrophe.skp',
    'Tom & Jerry.skp',
    'a;b.skp',
    'a,b.skp',
    'wow+1=2 #3 @home.skp',
    '-leading dash.skp',
  ])('names the file on Windows, where %j is literal inside double quotes', (name) => {
    expect(hewCliConvertCommand(name, WINDOWS)).toEqual({
      command: String.raw`"%LOCALAPPDATA%\Hew\hew-cli.exe" dispatch hew.doc.save "{""path"":""${name.slice(0, -4)}.hew""}" --file "${name}"`,
      namesFile: true,
    })
  })

  it.each(['two\nlines.skp', 'tab\there.skp', 'esc\u001b[2J.skp', 'half \ud800 pair.skp'])('falls back to a placeholder for %j, which cannot be typed', (name) => {
    expect(hewCliConvertCommand(name, LINUX)).toEqual({
      command: `hew-cli dispatch hew.doc.save '{"path":"model.hew"}' --file 'model.skp'`,
      namesFile: false,
    })
  })
})
