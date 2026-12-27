/**
 * tagPaths.ts: a tag's path as the document stores it, for reading and
 * for acting on it.
 *
 * A tag is a list of segments, outer folder first. The kernel's older calls
 * join them with "/", which cannot tell a tag nested in a folder from one
 * whose own name holds a "/" (a SketchUp layer "Doors/Windows"), so
 * everything here uses the calls that carry the segments. A scene without
 * them (the viewer's kernel, a test's stand-in) falls back to the joined
 * ones.
 */

interface TagReads {
  node_tags(kind: number, id: bigint): string[]
  node_tag_segments?(kind: number, id: bigint): string[]
}

interface TagRegistryReads {
  tag_meta_paths(): string[]
  tag_meta_segments?(): string[]
}

interface TagWrites {
  set_tag_hidden(path: string, hidden: boolean): void
  set_tag_hidden_at?(path: string[], hidden: boolean): void
  delete_tag(path: string): void
  delete_tag_at?(path: string[]): void
  rename_tag(path: string, newPath: string): void
  rename_tag_at?(path: string[], newPath: string[]): void
}

/** A typed tag path ("Structure/Roof") as segments: trimmed, blanks dropped. */
export function splitTagPath(joined: string): string[] {
  return joined.split('/').map((s) => s.trim()).filter((s) => s.length > 0)
}

function fromSegments(raw: string[]): string[][] {
  return raw.map((s) => JSON.parse(s) as string[])
}

/** The tag paths a node carries, in the document's order. */
export function nodeTagPaths(scene: TagReads, kind: number, id: bigint): string[][] {
  const paths = scene.node_tag_segments !== undefined
    ? fromSegments(scene.node_tag_segments(kind, id))
    : scene.node_tags(kind, id).map(splitTagPath)
  return paths.filter((path) => path.length > 0)
}

/** Every tag path the document knows, parallel to `tag_meta_hidden()`. */
export function knownTagPaths(scene: TagRegistryReads): string[][] {
  return scene.tag_meta_segments !== undefined
    ? fromSegments(scene.tag_meta_segments())
    : Array.from(scene.tag_meta_paths()).map(splitTagPath)
}

/** The tag paths a resolved Scene hides. */
export function hiddenTagPathsOf(resolved: {
  hidden_tag_paths(): string[]
  hidden_tag_segments?(): string[]
}): string[][] {
  return resolved.hidden_tag_segments !== undefined
    ? fromSegments(resolved.hidden_tag_segments())
    : resolved.hidden_tag_paths().map(splitTagPath)
}

export function setTagHidden(scene: TagWrites, path: string[], hidden: boolean): void {
  if (scene.set_tag_hidden_at !== undefined) scene.set_tag_hidden_at(path, hidden)
  else scene.set_tag_hidden(path.join('/'), hidden)
}

export function deleteTag(scene: TagWrites, path: string[]): void {
  if (scene.delete_tag_at !== undefined) scene.delete_tag_at(path)
  else scene.delete_tag(path.join('/'))
}

/**
 * Give the tag at `path` a new last segment, its folders kept. A "/" typed
 * into a plain name makes folders, as it does for a new tag; in a name that
 * already holds one it stays part of the name.
 */
export function renameTag(scene: TagWrites, path: string[], newName: string): void {
  const own = path[path.length - 1] ?? ''
  const next = [...path.slice(0, -1), ...(own.includes('/') ? [newName] : splitTagPath(newName))]
  if (scene.rename_tag_at !== undefined) scene.rename_tag_at(path, next)
  else scene.rename_tag(path.join('/'), next.join('/'))
}

/**
 * The segments of a typed tag: the known tag that reads exactly so (its name
 * may hold a "/"), unless a nested one does, else the typed path split at "/".
 */
export function typedTagPath(scene: TagRegistryReads, typed: string): string[] {
  const nested = splitTagPath(typed)
  if (!typed.includes('/')) return nested
  const reads = knownTagPaths(scene).filter((p) => p.join('/').trim() === typed.trim())
  return reads.some((p) => p.length === nested.length) ? nested : (reads[0] ?? nested)
}
