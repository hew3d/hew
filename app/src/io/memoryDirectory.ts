/**
 * The part of the directory-handle API Hew's browser stores use, held in
 * memory (see `originRoot` in `opfs.ts`). Failures carry the same
 * `DOMException` names as the real thing, which the stores read.
 */

type Entry = MemoryDirectory | MemoryFile

/* oxlint-disable lingui/no-unlocalized-strings -- developer-facing DOMException
   messages, as the browser's own are */

const notFound = (name: string) => new DOMException(`No entry named ${name}.`, 'NotFoundError')
const wrongKind = (name: string) => new DOMException(`${name} is the other kind of entry.`, 'TypeMismatchError')

class MemoryFile {
  readonly kind = 'file'
  data = new Uint8Array(0)
  lastModified = Date.now()

  constructor(readonly name: string) {}

  async getFile(): Promise<File> {
    return new File([this.data], this.name, { lastModified: this.lastModified })
  }

  /** As on disk, nothing changes until `close`. */
  async createWritable() {
    const chunks: BlobPart[] = []
    return {
      write: async (chunk: BlobPart) => {
        // A copy: the caller may reuse its buffer before `close`.
        chunks.push(new Blob([chunk]))
      },
      close: async () => {
        this.data = new Uint8Array(await new Blob(chunks).arrayBuffer())
        this.lastModified = Date.now()
      },
      abort: async () => {
        chunks.length = 0
      },
    }
  }
}

class MemoryDirectory {
  readonly kind = 'directory'
  private readonly children = new Map<string, Entry>()

  constructor(readonly name: string) {}

  async getDirectoryHandle(name: string, options?: { create?: boolean }): Promise<MemoryDirectory> {
    const found = this.children.get(name)
    if (found instanceof MemoryDirectory) return found
    if (found) throw wrongKind(name)
    if (!options?.create) throw notFound(name)
    const made = new MemoryDirectory(name)
    this.children.set(name, made)
    return made
  }

  async getFileHandle(name: string, options?: { create?: boolean }): Promise<MemoryFile> {
    const found = this.children.get(name)
    if (found instanceof MemoryFile) return found
    if (found) throw wrongKind(name)
    if (!options?.create) throw notFound(name)
    const made = new MemoryFile(name)
    this.children.set(name, made)
    return made
  }

  async removeEntry(name: string, options?: { recursive?: boolean }): Promise<void> {
    const found = this.children.get(name)
    if (!found) throw notFound(name)
    if (found instanceof MemoryDirectory && found.children.size > 0 && !options?.recursive) {
      throw new DOMException(`${name} is not empty.`, 'InvalidModificationError')
    }
    this.children.delete(name)
  }

  // Over a copy, so a caller may remove entries as it goes.
  async *entries(): AsyncGenerator<[string, Entry]> {
    yield* [...this.children]
  }

  async *keys(): AsyncGenerator<string> {
    yield* [...this.children.keys()]
  }

  async *values(): AsyncGenerator<Entry> {
    yield* [...this.children.values()]
  }
}

export function memoryDirectory(name: string): FileSystemDirectoryHandle {
  return new MemoryDirectory(name) as unknown as FileSystemDirectoryHandle
}
