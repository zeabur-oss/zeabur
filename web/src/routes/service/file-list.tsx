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
import { mountOf, sourceOf, type Entry, type Files, type Mount } from "@/routes/service/file-paths"
import { RefusedFiles } from "@/routes/service/file-states"
import { EntryTable, type Dialogs } from "@/routes/service/file-tables"
import { Button } from "@zeabur-oss/design-system/components/button"
import { Menu, MenuContent, MenuItem, MenuTrigger } from "@zeabur-oss/design-system/components/menu"

const kernel = ["proc", "sys", "dev"]

/** The top folder leaves out what the kernel shows as files. */
const shownIn = (path: string, entries: Entry[]) =>
  path === "/" ? entries.filter((e) => !kernel.includes(e.name)) : entries

/** A list this long gets a filter. */
const FILTERED = 12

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
  const writable = mount !== undefined && !mount.readOnly
  const upload = (chosen: File[]) => onDialog({ kind: "upload", files: chosen })
  const items = shownIn(path, list.data?.items ?? [])
  const total = list.data?.totalSize ?? 0
  return (
    <>
      <DropZone path={path} onFiles={writable && !why && list.isSuccess ? upload : undefined}>
        <FileCard>
          <FileBar whose={whose} path={path} onOpen={onOpen}>
            <GoTo files={files} onOpen={onOpen} />
            <FolderActions mount={mount} why={why} onFiles={upload} onDialog={onDialog} />
          </FileBar>
          {total > FILTERED || filter ? (
            <div className="px-3 py-2">
              <FilterField value={filter} onChange={setFilter} label={t("files.filter")} />
            </div>
          ) : null}
          {list.isPending || list.isError ? (
            <div className="p-4">
              {list.isPending ? (
                <LoadingRows label={t("files.loading")} />
              ) : (
                <FolderProblem error={list.error} project={place.project} />
              )}
            </div>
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
          {list.data ? <Capped list={list.data} shown={items.length} /> : null}
        </FileCard>
      </DropZone>
      {mount ? <FileNote mount={mount} /> : null}
    </>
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
  const writable = mount !== undefined && !mount.readOnly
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
function Capped({ list, shown }: { list: Schemas.FileList; shown: number }) {
  const t = useT()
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

function FolderProblem({ error, project }: { error: unknown; project: string }) {
  const problem = toProblem(error)
  if (isRefusal(problem)) return <RefusedFiles project={project} problem={problem} />
  return <Problem problem={problem} />
}
