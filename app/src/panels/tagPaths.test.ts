import { describe, expect, it, vi } from 'vitest'
import {
  deleteTag,
  hiddenTagPathsOf,
  knownTagPaths,
  nodeTagPaths,
  renameTag,
  setTagHidden,
  typedTagPath,
} from './tagPaths'
import { seedHiddenTagPathsFromRegistry, unionHiddenLeafIds } from '../io/hiddenNodes'
import { tagPathKey } from './tagModel'

const TAGS = [['Doors/Windows'], ['Doors', 'Windows'], [' Trim ']]

function makeScene() {
  return {
    node_tags: () => TAGS.map((p) => p.join('/')),
    node_tag_segments: () => TAGS.map((p) => JSON.stringify(p)),
    tag_meta_paths: () => TAGS.map((p) => p.join('/')),
    tag_meta_segments: () => TAGS.map((p) => JSON.stringify(p)),
    tag_meta_hidden: () => new Uint8Array([1, 0, 1]),
    set_tag_hidden: vi.fn(),
    set_tag_hidden_at: vi.fn(),
    delete_tag: vi.fn(),
    delete_tag_at: vi.fn(),
    rename_tag: vi.fn(),
    rename_tag_at: vi.fn(),
  }
}

describe('tag paths', () => {
  it('reads names holding a slash or outer spaces whole', () => {
    const scene = makeScene()
    expect(nodeTagPaths(scene, 0, 1n)).toEqual(TAGS)
    expect(knownTagPaths(scene)).toEqual(TAGS)
    const resolved = { hidden_tag_paths: () => ['A/B'], hidden_tag_segments: () => ['["A/B"]'] }
    expect(hiddenTagPathsOf(resolved)).toEqual([['A/B']])
  })

  it('falls back to the joined calls where the scene has no others', () => {
    const scene = { node_tags: () => ['A / B', ''], tag_meta_paths: () => ['A/B'] }
    expect(nodeTagPaths(scene, 0, 1n)).toEqual([['A', 'B']])
    expect(knownTagPaths(scene)).toEqual([['A', 'B']])
    expect(hiddenTagPathsOf({ hidden_tag_paths: () => ['A/B'] })).toEqual([['A', 'B']])
  })

  it('hides, deletes and renames the tag as it is stored', () => {
    const scene = makeScene()
    setTagHidden(scene, ['Doors/Windows'], true)
    expect(scene.set_tag_hidden_at).toHaveBeenCalledWith(['Doors/Windows'], true)
    deleteTag(scene, [' Trim '])
    expect(scene.delete_tag_at).toHaveBeenCalledWith([' Trim '])
    renameTag(scene, ['Doors/Windows'], 'Doors/Frames')
    expect(scene.rename_tag_at).toHaveBeenLastCalledWith(['Doors/Windows'], ['Doors/Frames'])
    // In a plain name a typed "/" makes folders, as for a new tag.
    renameTag(scene, ['House', 'Oak'], 'Wood/Ash')
    expect(scene.rename_tag_at).toHaveBeenLastCalledWith(['House', 'Oak'], ['House', 'Wood', 'Ash'])
    expect(scene.set_tag_hidden).not.toHaveBeenCalled()
    expect(scene.delete_tag).not.toHaveBeenCalled()
    expect(scene.rename_tag).not.toHaveBeenCalled()
  })

  it('a typed path names the known tag that reads so, a nested one first', () => {
    const only = (paths: string[][]) => ({
      tag_meta_paths: () => paths.map((p) => p.join('/')),
      tag_meta_segments: () => paths.map((p) => JSON.stringify(p)),
    })
    expect(typedTagPath(only([['Doors/Windows']]), 'Doors/Windows')).toEqual(['Doors/Windows'])
    expect(typedTagPath(only(TAGS), 'Doors/Windows')).toEqual(['Doors', 'Windows'])
    expect(typedTagPath(only([]), ' Doors / Windows ')).toEqual(['Doors', 'Windows'])
  })

  it('a hidden tag named with a slash hides what carries it, and only that', () => {
    const scene = {
      ...makeScene(),
      user_hidden_kinds: () => new Uint8Array(),
      user_hidden_ids: () => new BigUint64Array(),
      object_ids: () => new BigUint64Array([1n, 2n]),
      group_ids: () => new BigUint64Array(),
      instance_ids: () => new BigUint64Array(),
      group_members: () => [],
      node_tag_segments: (_kind: number, id: bigint) => [JSON.stringify(TAGS[id === 1n ? 0 : 1])],
    }
    const hidden = seedHiddenTagPathsFromRegistry(scene)
    expect(hidden).toEqual(new Set([tagPathKey(['Doors/Windows']), tagPathKey([' Trim '])]))
    expect(unionHiddenLeafIds(scene, new Set(), hidden).objectIds).toEqual([1n])
  })
})
