import type { ReactNode, Ref } from "react"
import SearchIcon from "~icons/ph/magnifying-glass"
import UploadIcon from "~icons/ph/upload-simple"

import { Nothing } from "@/components/files/contents"
import type { Order } from "@/components/files/entries"
import { Rows, type Point, type RowsProps } from "@/components/files/list"
import type { View } from "@/components/files/toolbar"
import type { Read } from "@/components/files/use-entries"
import { LoadingRows } from "@/components/page"
import { useT } from "@/i18n"
import { cn } from "@/lib/utils"
import { Button } from "@zeabur-oss/design-system/components/button"

/** The folder on screen: its rows, or why there are none. */
export function FolderView({
  ref,
  read,
  find,
  takes,
  cursor,
  renderProblem,
  onChooseFiles,
  onClear,
  onFolderMenu,
  ...rows
}: RowsProps & {
  ref: Ref<HTMLDivElement>
  view: View
  order: Order
  onOrder: (order: Order) => void
  read: Read
  find?: string
  /** New entries may be put here. */
  takes: boolean
  cursor: number
  renderProblem: (error: unknown) => ReactNode
  onChooseFiles: () => void
  onClear: () => void
  onFolderMenu: (point: Point) => void
}) {
  const t = useT()
  const { dropping, folder, id } = rows
  const none = () => {
    if (read.searching) return <Nothing icon={SearchIcon} title={t("files.notFound", find ?? "")} />
    if (!takes) return <Nothing icon={UploadIcon} title={t("files.empty")} />
    return (
      <Nothing
        icon={UploadIcon}
        title={t("files.dropHere")}
        action={
          <Button variant="secondary" size="sm" onClick={onChooseFiles}>
            {t("files.choose")}
          </Button>
        }
      />
    )
  }
  const shown = () => {
    if (rows.rows.length > 0) return <Rows {...rows} />
    if (read.pending)
      return (
        <div className="p-4">
          <LoadingRows label={t("files.loading")} />
        </div>
      )
    return read.error ? <div className="p-4">{renderProblem(read.error)}</div> : none()
  }
  return (
    <div
      ref={ref}
      role="grid"
      tabIndex={0}
      aria-label={t("files.list")}
      aria-multiselectable
      aria-activedescendant={cursor < 0 ? undefined : `${id}-${cursor}`}
      {...dropping.onto(folder)}
      onClick={onClear}
      onContextMenu={(event) => {
        event.preventDefault()
        onFolderMenu({ x: event.clientX, y: event.clientY })
      }}
      className={cn(
        "min-h-0 flex-1 overflow-auto outline-none select-none",
        // The row the keyboard is at shows it.
        cursor < 0 && "focus-inset",
        dropping.over === folder && "bg-(--brand-soft)",
      )}
    >
      {shown()}
    </div>
  )
}
