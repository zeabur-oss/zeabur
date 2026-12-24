import { useQuery } from "@tanstack/react-query"
import { useDeferredValue, useRef, useState, type DragEvent, type ReactNode } from "react"
import { toast } from "sonner"
import DotsThreeIcon from "~icons/ph/dots-three"
import FolderPlusIcon from "~icons/ph/folder-plus"
import PencilSimpleIcon from "~icons/ph/pencil-simple"

import { toProblem, type Schemas } from "@/api/client"
import { listQuery, type Place } from "@/api/files"
import { Hint } from "@/components/bits"
import { useFilePicker, WriteButton } from "@/components/file-manager"
import { FilterField } from "@/components/filter-field"
import { useGateReason, useHereGate } from "@/components/gate"
import { LoadingRows } from "@/components/page"
import { Problem } from "@/components/problem"
import { isRefusal } from "@/components/refused"
import { useT } from "@/i18n"
import { FileBar, GoTo } from "@/routes/service/file-bar"
import { FileCard, FileNote, Say } from "@/routes/service/file-card"
import { mountOf, sourceOf, type Files, type Mount } from "@/routes/service/file-paths"
import { RefusedFiles } from "@/routes/service/file-states"
import { EntryTable, type Dialogs } from "@/routes/service/file-tables"
import { Button } from "@zeabur-oss/design-system/components/button"
import { Menu, MenuContent, MenuItem, MenuTrigger } from "@zeabur-oss/design-system/components/menu"

const kernel = ["proc", "sys", "dev"]

/** The top folder leaves out what the kernel shows as files. */
const shownIn = (path: string, list?: Schemas.FileList) => {
  const entries = list?.items ?? []
  return path === "/" ? entries.filter((e) => !kernel.includes(e.name)) : entries
}

/** A list this long gets a filter. */
const FILTERED = 12

const takesFiles = (mount?: Mount) => mount !== undefined && !mount.readOnly

export function FolderView({
  place,
  files,
  path,
  whose,
  onOpen,
  onFile,
  onDialog,
}: {
  place: Place
  files: Files
  path: string
  whose: ReactNode
  onOpen: (path: string) => void
  onFile: (name: string) => void
  onDialog: (dialog: Dialogs) => void
}) {
  const t = useT()
  const [filter, setFilter] = useState("")
  const deferred = useDeferredValue(filter)
  const list = useQuery({
    ...listQuery(place, path, deferred),
    placeholderData: (previous) => previous,
  })
  const mount = mountOf(files.mounts, path)
  const why = useGateReason()(useHereGate("openTerminal"))
  const takes = takesFiles(mount) && !why && list.isSuccess
  const upload = (chosen: File[]) => onDialog({ kind: "upload", files: chosen })
  const items = shownIn(path, list.data)
  return (
    <>
      <DropZone path={path} onFiles={takes ? upload : undefined}>
        <FileCard>
          <FileBar whose={whose} path={path} onOpen={onOpen}>
            <GoTo files={files} onOpen={onOpen} />
            <FolderActions mount={mount} why={why} onFiles={upload} onDialog={onDialog} />
          </FileBar>
          <NameFilter total={list.data?.totalSize} value={filter} onChange={setFilter} />
          {list.isPending || list.isError ? (
            <Unlisted error={list.error} project={place.project} />
          ) : (
            <EntryTable
              place={place}
              files={files}
              path={path}
              entries={items}
              empty={<Say>{t(deferred ? "files.noMatch" : "files.empty")}</Say>}
              onFolder={onOpen}
              onFile={onFile}
              onDialog={onDialog}
            />
          )}
          <Capped list={list.data} shown={items.length} />
        </FileCard>
      </DropZone>
      <FileNote mount={mount} />
    </>
  )
}

function NameFilter({
  total = 0,
  value,
  onChange,
}: {
  total?: number
  value: string
  onChange: (value: string) => void
}) {
  const t = useT()
  if (total <= FILTERED && !value) return null
  return (
    <div className="px-3 py-2">
      <FilterField value={value} onChange={onChange} label={t("files.filter")} />
    </div>
  )
}

function FolderActions({
  mount,
  why,
  onFiles,
  onDialog,
}: {
  mount?: Mount
  /** Why the person may not write here. */
  why?: string
  onFiles: (files: File[]) => void
  onDialog: (dialog: Dialogs) => void
}) {
  const t = useT()
  const source = sourceOf(mount)
  const picker = useFilePicker(onFiles)
  const writable = takesFiles(mount)
  const menu = source ? (
    <MenuItem onClick={() => onDialog({ kind: "editor", source })}>
      <PencilSimpleIcon aria-hidden="true" />
      {t("files.edit", source.name)}
    </MenuItem>
  ) : writable && !why ? (
    <MenuItem onClick={() => onDialog({ kind: "folder" })}>
      <FolderPlusIcon aria-hidden="true" />
      {t("files.newFolder")}
    </MenuItem>
  ) : null
  return (
    <>
      {writable ? (
        <>
          <WriteButton why={why} label={t("files.uploadFiles")} onClick={picker.open} />
          {picker.input}
        </>
      ) : null}
      {menu ? (
        <Menu>
          <MenuTrigger
            render={
              <Button variant="outline" size="icon-sm" aria-label={t("files.folderActions")} />
            }
          >
            <DotsThreeIcon aria-hidden="true" />
          </MenuTrigger>
          <MenuContent align="end">{menu}</MenuContent>
        </Menu>
      ) : null}
    </>
  )
}

/** The dropped files; a folder among them is left out. */
function dropped(transfer: DataTransfer): { files: File[]; folders: boolean } {
  const items = [...transfer.items].filter((item) => item.kind === "file")
  const files = items.filter((item) => !item.webkitGetAsEntry()?.isDirectory)
  return {
    files: files.map((item) => item.getAsFile()).filter((file) => file !== null),
    folders: files.length < items.length,
  }
}

function DropZone({
  path,
  onFiles,
  children,
}: {
  path: string
  /** Nothing when the folder takes no files. */
  onFiles?: (files: File[]) => void
  children: ReactNode
}) {
  const t = useT()
  const [over, setOver] = useState(false)
  const depth = useRef(0)
  if (!onFiles) return children
  const carries = (event: DragEvent) => event.dataTransfer.types.includes("Files")
  const end = () => {
    depth.current = 0
    setOver(false)
  }
  return (
    <div
      role="group"
      aria-label={t("files.dropHere")}
      className="relative"
      onDragEnter={(event) => {
        if (!carries(event)) return
        depth.current += 1
        setOver(true)
      }}
      onDragOver={(event) => {
        if (carries(event)) event.preventDefault()
      }}
      onDragLeave={() => {
        depth.current -= 1
        if (depth.current <= 0) end()
      }}
      onDrop={(event) => {
        if (!carries(event)) return
        event.preventDefault()
        end()
        const { files, folders } = dropped(event.dataTransfer)
        if (folders) toast.info(t("files.foldersLeftOut"))
        if (files.length > 0) onFiles(files)
      }}
    >
      {children}
      {over ? (
        <div className="pointer-events-none absolute inset-0 flex items-center justify-center rounded-xl border border-brand bg-card/90 p-4 text-center type-body font-medium text-main">
          {t("files.dropTo", path)}
        </div>
      ) : null}
    </div>
  )
}

/** A list the server cut short says so. */
function Capped({ list, shown }: { list?: Schemas.FileList; shown: number }) {
  const t = useT()
  if (!list) return null
  if (!list.more && list.items.length >= list.totalSize) return null
  return (
    <p className="flex items-center gap-1 px-4 py-2 type-meta text-secondary">
      {list.more
        ? t("files.shownOfMore", shown, list.totalSize)
        : t("files.shownOf", shown, list.totalSize)}
      <Hint label={t("files.shownOfHint", list.items.length)}>
        {t("files.shownOfHint", list.items.length)}
      </Hint>
    </p>
  )
}

/** A folder that is being read, or could not be. */
function Unlisted({ error, project }: { error: unknown; project: string }) {
  const t = useT()
  const problem = error ? toProblem(error) : undefined
  return (
    <div className="p-4">
      {!problem ? (
        <LoadingRows label={t("files.loading")} />
      ) : isRefusal(problem) ? (
        <RefusedFiles project={project} problem={problem} />
      ) : (
        <Problem problem={problem} />
      )}
    </div>
  )
}
