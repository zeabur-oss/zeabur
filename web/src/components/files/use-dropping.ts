import { useRef, useState, type DragEvent } from "react"
import { toast } from "sonner"

import type { Listed } from "@/api/file-pages"
import { parentOf, within } from "@/api/paths"
import { useT } from "@/i18n"

export function canDrop(entries: readonly Listed[], folder: string) {
  return (
    !entries.some((e) => e.folder && within(folder, e.path)) &&
    entries.some((e) => parentOf(e.path) !== folder)
  )
}

const MOVED = "application/x-zeabur-files"

/** The dropped files; a folder among them is left out. */
function dropped(transfer: DataTransfer): { files: File[]; folders: boolean } {
  const items = [...transfer.items].filter((item) => item.kind === "file")
  const files = items.filter((item) => !item.webkitGetAsEntry()?.isDirectory)
  return {
    files: files.map((item) => item.getAsFile()).filter((file) => file !== null),
    folders: files.length < items.length,
  }
}

/** Dragging entries onto a folder moves them; dropping files of the computer uploads them. */
export function useDropping({
  takes,
  onMove,
  onFiles,
}: {
  /** Whether the folder takes new entries now. */
  takes: (folder: string) => boolean
  onMove: (entries: Listed[], folder: string) => void
  onFiles: (files: File[], folder: string) => void
}) {
  const t = useT()
  const [over, setOver] = useState<string>()
  const moving = useRef<Listed[]>([])
  const accepts = (event: DragEvent, folder: string) =>
    takes(folder) && (!event.dataTransfer.types.includes(MOVED) || canDrop(moving.current, folder))
  const carries = ({ dataTransfer: { types } }: DragEvent) =>
    types.includes(MOVED) || types.includes("Files")
  return {
    /** The folder something is held over. */
    over,
    from: (entries: Listed[]) => ({
      draggable: true,
      onDragStart: (event: DragEvent) => {
        moving.current = entries
        event.dataTransfer.effectAllowed = "move"
        event.dataTransfer.setData(MOVED, "")
      },
      onDragEnd: () => {
        moving.current = []
        setOver(undefined)
      },
    }),
    onto: (folder: string) => ({
      onDragOver: (event: DragEvent) => {
        if (!carries(event)) return
        // Also where nothing may be put, so that the browser does not open the file.
        event.preventDefault()
        event.stopPropagation()
        const taken = accepts(event, folder)
        if (!taken) event.dataTransfer.dropEffect = "none"
        setOver(taken ? folder : undefined)
      },
      onDragLeave: (event: DragEvent) => {
        const next = event.relatedTarget
        if (!(next instanceof Node) || !event.currentTarget.contains(next)) setOver(undefined)
      },
      onDrop: (event: DragEvent) => {
        if (!carries(event)) return
        event.preventDefault()
        event.stopPropagation()
        setOver(undefined)
        if (!accepts(event, folder)) return
        if (event.dataTransfer.types.includes(MOVED)) return onMove(moving.current, folder)
        const { files, folders } = dropped(event.dataTransfer)
        if (folders) toast.info(t("files.foldersLeftOut"))
        if (files.length > 0) onFiles(files, folder)
      },
    }),
  }
}

export type Dropping = ReturnType<typeof useDropping>
