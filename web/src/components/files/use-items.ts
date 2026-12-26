import { toast } from "sonner"
import RefreshIcon from "~icons/ph/arrow-clockwise"
import UndoIcon from "~icons/ph/arrow-counter-clockwise"
import PasteIcon from "~icons/ph/clipboard-text"
import CopyIcon from "~icons/ph/copy"
import RenameIcon from "~icons/ph/cursor-text"
import DownloadIcon from "~icons/ph/download-simple"
import EyeIcon from "~icons/ph/eye"
import FileIcon from "~icons/ph/file"
import FilePlusIcon from "~icons/ph/file-plus"
import FolderOpenIcon from "~icons/ph/folder-open"
import FolderPlusIcon from "~icons/ph/folder-simple-plus"
import PathIcon from "~icons/ph/link"
import CutIcon from "~icons/ph/scissors"
import AllIcon from "~icons/ph/selection-all"
import TerminalIcon from "~icons/ph/terminal-window"
import TrashIcon from "~icons/ph/trash"
import UploadIcon from "~icons/ph/upload-simple"

import type { Listed } from "@/api/file-pages"
import { topmost } from "@/components/files/entries"
import { type Item } from "@/components/point-menu"
import type { FileAction, FileSource } from "@/components/files/source"
import type { Writes } from "@/components/files/use-writes"
import { useT } from "@/i18n"
import { copyText } from "@/lib/copy"

/** What was cut or copied, until it is pasted. */
export interface Clip {
  how: "move" | "copy"
  entries: Listed[]
}

/** Downloads each file as if its link had been pressed. */
function downloadAll(files: { href: string; name: string }[]) {
  for (const { href, name } of files) {
    const link = document.createElement("a")
    link.href = href
    link.download = name
    document.body.append(link)
    link.click()
    link.remove()
  }
}

/** Downloads them all; nothing when one of them cannot be. */
function downloading(source: FileSource, entries: Listed[]) {
  const files = entries.flatMap((e) => {
    const href = source.download(e)
    return href ? [{ href, name: e.folder ? `${e.name}.tar` : e.name }] : []
  })
  return files.length > 0 && files.length === entries.length ? () => downloadAll(files) : undefined
}

/** Left out of its menu when it does nothing now. */
const item = (
  icon: Item["icon"],
  label: string,
  run: (() => void) | undefined,
  shortcut?: string,
): Item[] => (run ? [{ icon, label, run, keys: shortcut }] : [])

/** What can be done with the chosen entries or with the folder on screen, for the menus and the
 * keys alike. */
export function useItems({
  source,
  folder,
  rows,
  clip,
  takes,
  writes,
  onClip,
  onOpen,
  onPreview,
  onRename,
  onDelete,
  onMake,
  onUpload,
  onAll,
}: {
  source: FileSource
  folder: string
  rows: Listed[]
  clip?: Clip
  /** Whether a folder takes new entries now. */
  takes: (folder: string) => boolean
  writes: Writes
  onClip: (clip: Clip | undefined) => void
  onOpen: (entry: Listed) => void
  onPreview: () => void
  onRename: (entry: Listed) => void
  onDelete: (entries: Listed[]) => void
  onMake: (kind: "file" | "folder") => Promise<void>
  onUpload: () => void
  onAll: () => void
}) {
  const t = useT()
  const { openTerminal } = source

  const copyPath = (path: string): Item => ({
    icon: PathIcon,
    label: t("files.copyPath"),
    run: () => void copyText(source.address(path), () => toast.success(t("files.pathCopied"))),
  })
  const paste = (into: string) => {
    if (!clip || !takes(into)) return undefined
    return () => {
      if (clip.how === "move") onClip(undefined)
      void writes.transfer(clip.entries, into, clip.how)
    }
  }
  const terminalIn = (entry: Listed | undefined) =>
    entry?.folder && openTerminal ? () => openTerminal(entry.path) : undefined

  /** What the entries allow, each action with what it runs. */
  const actionsOf = (entries: Listed[]) => {
    const only = entries.length === 1 ? entries[0] : undefined
    const allowed = entries.map((e) => source.allows(e))
    const having = (action: FileAction, run: () => void) =>
      entries.length > 0 && !writes.busy && allowed.every((a) => a.has(action)) ? run : undefined
    return {
      only,
      open: only?.opens ? () => onOpen(only) : undefined,
      preview: only?.opens && !only.folder ? onPreview : undefined,
      cut: having("move", () => onClip({ how: "move", entries })),
      copy: having("copy", () => onClip({ how: "copy", entries })),
      rename: only && having("move", () => onRename(only)),
      download: downloading(source, entries),
      remove: having("delete", () => onDelete(topmost(entries))),
    }
  }

  const removalItems = (can: ReturnType<typeof actionsOf>, count: number): Item[] => {
    const stop = can.only && source.stopKeeping?.(can.only.path)
    return stop
      ? [
          {
            icon: stop.restore ? UndoIcon : TrashIcon,
            label: stop.label,
            run: stop.run,
            destructive: !stop.restore,
          },
        ]
      : item(
          TrashIcon,
          count > 1 ? t("files.deleteMany", count) : t("files.delete"),
          can.remove,
          keys.delete,
        ).map((remove) => ({ ...remove, destructive: true }))
  }

  const making: Item[] = takes(folder)
    ? [
        {
          icon: FilePlusIcon,
          label: t("files.newFile"),
          run: () => (source.newFile ? source.newFile(folder) : void onMake("file")),
        },
        { icon: FolderPlusIcon, label: t("files.newFolder"), run: () => void onMake("folder") },
        { icon: UploadIcon, label: t("files.uploadFiles"), run: onUpload },
      ]
    : []

  return {
    making,
    forEntries: (entries: Listed[]): Item[][] => {
      const can = actionsOf(entries)
      const several = entries.length > 1
      return [
        [
          ...item(
            entries[0]?.folder ? FolderOpenIcon : FileIcon,
            t("files.open"),
            can.open,
            keys.open,
          ),
          ...item(EyeIcon, t("files.quickLook"), can.preview, t("files.space")),
        ],
        [
          ...item(CutIcon, t("files.cut"), can.cut, keys.cut),
          ...item(CopyIcon, t("files.copy"), can.copy, keys.copy),
          ...item(
            PasteIcon,
            t("files.pasteInto"),
            can.only?.folder ? paste(can.only.path) : undefined,
          ),
        ],
        [
          ...item(RenameIcon, t("files.rename"), can.rename, keys.rename).map((rename) => ({
            ...rename,
            takesFocus: true,
          })),
          ...item(
            DownloadIcon,
            several ? t("files.downloadMany", entries.length) : t("files.download"),
            can.download,
          ),
          ...(can.only ? [copyPath(can.only.path)] : []),
          ...item(TerminalIcon, t("files.terminal"), terminalIn(can.only)),
        ],
        removalItems(can, entries.length),
      ]
    },
    forFolder: [
      making,
      [
        ...item(PasteIcon, t("files.paste"), paste(folder), keys.paste),
        ...item(AllIcon, t("files.selectAll"), rows.length > 0 ? onAll : undefined, keys.all),
        ...item(UndoIcon, t("files.undo"), writes.canUndo ? writes.undo : undefined, keys.undo),
      ],
      [
        {
          icon: RefreshIcon,
          label: t("files.refresh"),
          run: () => void source.refresh().then(() => toast.success(t("files.refreshed"))),
        },
        copyPath(folder),
      ],
    ] satisfies Item[][],
    byKey: (entries: Listed[]) => {
      const can = actionsOf(entries)
      const { copy } = can
      return {
        onOpen: can.open,
        onPreview: can.preview,
        onRename: can.rename,
        onDelete: can.remove,
        onCut: can.cut,
        onCopy:
          copy &&
          (() => {
            copy()
            toast.success(t("files.copied", entries.length))
          }),
        onPaste: paste(folder),
        onUndo: writes.canUndo ? writes.undo : undefined,
      }
    },
  }
}

const mac = typeof navigator !== "undefined" && /Mac|iPhone|iPad/.test(navigator.platform)
const cmd = mac ? "⌘" : "Ctrl+"

/** As the keys show them. */
const keys = {
  open: "↵",
  cut: `${cmd}X`,
  copy: `${cmd}C`,
  paste: `${cmd}V`,
  all: `${cmd}A`,
  undo: `${cmd}Z`,
  rename: "F2",
  delete: mac ? "⌘⌫" : "Delete",
}
