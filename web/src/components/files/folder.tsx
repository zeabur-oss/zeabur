import type { ReactNode, Ref } from "react"
import FolderOpenIcon from "~icons/ph/folder-open"
import UploadIcon from "~icons/ph/upload-simple"

import { EmptyPage, NothingFound } from "@/components/empty-page"
import type { Order } from "@/components/files/entries"
import type { Point } from "@/components/point-menu"
import { Rows, type RowsProps } from "@/components/files/list"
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
  onClearSearch,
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
  onClearSearch: () => void
  onClear: () => void
  onFolderMenu: (point: Point) => void
}) {
  const t = useT()
  const { dropping, folder, id } = rows
  const none = () => {
    if (read.searching)
      return <NothingFound framed title={t("files.notFound", find ?? "")} onClear={onClearSearch} />
    if (!takes) return <EmptyPage framed icon={FolderOpenIcon} title={t("files.empty")} />
    return (
      <EmptyPage framed icon={UploadIcon} title={t("files.empty")} text={t("files.dropHere")}>
        <Button variant="outline" size="sm" onClick={onChooseFiles}>
          {t("files.choose")}
        </Button>
      </EmptyPage>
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
        "min-h-0 flex-1 overflow-auto focus-inset select-none",
        dropping.over === folder && "bg-(--brand-soft)",
      )}
    >
      {shown()}
    </div>
  )
}
