import type { ComponentType } from "react"

import type {
  BodyOptions,
  CountOptions,
  FolderOptions,
  FoundOptions,
  Listed,
} from "@/api/file-pages"

/** What the person may do with an entry. */
export type FileAction =
  /** A folder takes new entries. */
  | "add"
  /** It can be renamed and moved. */
  | "move"
  | "copy"
  | "delete"
  /** Its contents may be shown without opening it. */
  | "preview"
  /** Its text can be saved in place. */
  | "edit"

/** Whose files an entry holds, which its icon and a word after its name say. */
export type Mark = "disk" | "config" | "secret" | "temp" | "volume" | "program" | "all" | "bucket"

/** The folder on screen, or a file open in it. */
export interface At {
  folder: string
  file?: string
}

/** What a file manager reads and changes. A container and a bucket each have one. */
export interface FileSource {
  list: (folder: string) => FolderOptions
  /** Searches everything below a folder; without it, a search looks at the entries already read. */
  find?: (folder: string, text: string) => FoundOptions
  read: (path: string) => BodyOptions
  /** Counts what a folder holds before it is deleted. */
  count?: (folder: string) => CountOptions
  /** What is at a path the person typed; nothing when there is nothing. */
  locate: (path: string) => Promise<At | undefined>

  allows: (entry: Pick<Listed, "path" | "folder">) => ReadonlySet<FileAction>
  /** Why nothing may be written, for the person's rights. */
  why?: string
  mark: (path: string) => Mark | undefined
  /** What becomes of a change at a path, in a sentence. */
  note: (path: string) => string | undefined
  /** What deleting these may break, in a sentence. */
  risk?: (paths: string[]) => string | undefined
  /** The largest file that can be uploaded, in bytes. */
  largest?: number
  /** Where an entry downloads from; nothing when it cannot be. */
  download: (entry: Listed) => string | undefined
  /** The path as other programs take it. */
  address: (path: string) => string
  openTerminal?: (folder: string) => void

  write: (
    path: string,
    file: File,
    options: { replace: boolean; onProgress?: (done: number) => void },
  ) => Promise<unknown>
  newFile?: (folder: string) => void
  stopKeeping?: (path: string) => { label: string; restore: boolean; run: () => void } | undefined
  makeFolder: (path: string) => Promise<unknown>
  move: (from: string, to: string, replace: boolean) => Promise<unknown>
  copy: (from: string, to: string, replace: boolean) => Promise<unknown>
  remove: (entry: Pick<Listed, "path" | "folder">) => Promise<unknown>
  /** Marks what was read as out of date. */
  refresh: () => Promise<unknown>

  /** Shows the open file. */
  Document: ComponentType<DocumentProps>
}

export interface DocumentProps {
  source: FileSource
  path: string
  /** The end of the toolbar, for the file's actions. */
  tools: HTMLElement | null
  onDelete: () => void
}

/** A row of the sidebar's first list: a folder with a purpose, or a bucket. */
export interface Place {
  key: string
  name: string
  mark: Mark
  /** Beside the name: what kind it is, or its size. */
  note?: string
  /** The folder it opens, which takes dropped files; absent when it opens something else. */
  folder?: string
  current: boolean
  onOpen: () => void
}
