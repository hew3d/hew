/**
 * The open-time notice's model (S14): `Scene.load_notes_json()` is a JSON
 * object with exactly two numeric keys, `groups_untangled` and
 * `items_in_two_groups`. Contract this oracle pins (module
 * `app/src/newer/loadNotes.ts`):
 *   NO_LOAD_NOTES                      = { groupsUntangled: 0, itemsInTwoGroups: 0 }
 *   parseLoadNotes(json)               malformed / missing / negative / non-number -> 0 per field
 *   readLoadNotes(scene)               a kernel without the call, or one that throws -> NO_LOAD_NOTES
 *   loadNotesLines(notes): string[]    zero counts say nothing; untangle sentence first
 */
import { describe, expect, it } from 'vitest'
import { NO_LOAD_NOTES, loadNotesLines, parseLoadNotes, readLoadNotes } from './loadNotes'

describe('parseLoadNotes', () => {
  it('reads the two keys', () => {
    expect(parseLoadNotes(JSON.stringify({ groups_untangled: 2, items_in_two_groups: 5 }))).toEqual({
      groupsUntangled: 2,
      itemsInTwoGroups: 5,
    })
  })
  it('reads anything malformed as nothing changed', () => {
    for (const bad of [undefined, null, '', 'nope', '[]', '3', '{"groups_untangled":"2","items_in_two_groups":-1}']) {
      expect(parseLoadNotes(bad as string | undefined | null)).toEqual(NO_LOAD_NOTES)
    }
  })
})

describe('readLoadNotes', () => {
  it('a kernel without the call, or one that throws, has nothing to say', () => {
    expect(readLoadNotes({})).toEqual(NO_LOAD_NOTES)
    expect(
      readLoadNotes({
        load_notes_json: () => {
          throw new Error('boom')
        },
      }),
    ).toEqual(NO_LOAD_NOTES)
  })
})

describe('loadNotesLines', () => {
  it('says nothing for zeros', () => {
    expect(loadNotesLines(NO_LOAD_NOTES)).toEqual([])
  })
  it('untangle: one and other forms', () => {
    expect(loadNotesLines({ groupsUntangled: 1, itemsInTwoGroups: 0 })).toEqual([
      '1 group was nested inside itself, so Hew moved it to the top level. Nothing was deleted.',
    ])
    expect(loadNotesLines({ groupsUntangled: 3, itemsInTwoGroups: 0 })).toEqual([
      '3 groups were nested inside themselves, so Hew moved them to the top level. Nothing was deleted.',
    ])
  })
  it('two groups: one and other forms', () => {
    expect(loadNotesLines({ groupsUntangled: 0, itemsInTwoGroups: 1 })).toEqual([
      '1 item was listed more than once in the file’s groups, so Hew kept it in one place. Nothing was deleted.',
    ])
    expect(loadNotesLines({ groupsUntangled: 0, itemsInTwoGroups: 4 })).toEqual([
      '4 items were listed more than once in the file’s groups, so Hew kept each in one place. Nothing was deleted.',
    ])
  })
  it('both: both sentences, untangle first', () => {
    expect(loadNotesLines({ groupsUntangled: 2, itemsInTwoGroups: 1 })).toEqual([
      '2 groups were nested inside themselves, so Hew moved them to the top level. Nothing was deleted.',
      '1 item was listed more than once in the file’s groups, so Hew kept it in one place. Nothing was deleted.',
    ])
  })
})
