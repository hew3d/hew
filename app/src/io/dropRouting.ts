/**
 * What a file dropped on the window is for, decided by its extension alone
 * and without regard to case (package P7). Web drops pass a bare file name;
 * desktop drops pass a full path, so the extension is read from the last
 * segment whichever separator the OS uses.
 *
 * - `open`: a Hew document (`.hew`), opened as the document.
 * - `import-skp`: a SketchUp file (`.skp`), opened as the document's own file.
 * - `import-model`: a model Hew imports into the document (`.stl`, `.dae`,
 *   `.glb`, `.gltf`), through the same steps as File ▸ Import.
 * - `image`: a picture Place Image arms (`.png`, `.jpg`, `.jpeg`).
 * - `plugin-package`: a `.hewplugin`, which no drop opens: the window says
 *   where plugins are installed from (D26), and where it does not do that,
 *   treats it as `unsupported`.
 * - `unsupported`: anything else, including `.hewx`, `model.hew.txt` and a
 *   name with no extension. A drop that holds one toasts once (UnsupportedFileType) and
 *   opens the first usable file beside it, if any.
 */
import { isPictureFileName } from '../tools/imageInfo'

export type DroppedFileKind = 'open' | 'import-model' | 'import-skp' | 'image' | 'plugin-package' | 'unsupported'

const MODEL_EXTENSIONS = new Set(['stl', 'dae', 'glb', 'gltf'])

export function classifyDroppedFile(name: string): DroppedFileKind {
  const base = name.split(/[/\\]/).pop() ?? name
  const dot = base.lastIndexOf('.')
  // No dot, or a leading dot only (`.hewx`): no extension to read.
  if (dot <= 0) return 'unsupported'
  const ext = base.slice(dot + 1).toLowerCase()
  if (ext === 'hew') return 'open'
  if (ext === 'skp') return 'import-skp'
  if (ext === 'hewplugin') return 'plugin-package'
  if (MODEL_EXTENSIONS.has(ext)) return 'import-model'
  if (isPictureFileName(base)) return 'image'
  return 'unsupported'
}

/** The index of the first dropped name Hew can use, or -1 if none is usable. */
export function firstDroppableIndex(names: readonly string[]): number {
  return names.findIndex((name) => {
    const kind = classifyDroppedFile(name)
    return kind !== 'unsupported' && kind !== 'plugin-package'
  })
}

/** The first dropped path Hew can use, or undefined if none is usable. */
export function firstDroppablePath(paths: readonly string[]): string | undefined {
  const i = firstDroppableIndex(paths)
  return i < 0 ? undefined : paths[i]
}
