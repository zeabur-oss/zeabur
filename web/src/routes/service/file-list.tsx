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
import { mountOf, sourceOf, type Files } from "@/routes/service/file-paths"
import { RefusedFiles } from "@/routes/service/file-states"
import { EntryTable, type Dialogs } from "@/routes/service/file-tables"
import { Button } from "@zeabur-oss/design-system/components/button"
import { Menu, MenuContent, MenuItem, MenuTrigger } from "@zeabur-oss/design-system/components/menu"

const kernel = ["/proc", "/sys", "/dev"]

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
  const source = sourceOf(mount)
  const why = useGateReason()(useHereGate("openTerminal"))
  const writable = mount !== undefined && !mount.readOnly
  const upload = (chosen: File[]) => onDialog({ kind: "upload", files: chosen })
  const picker = useFilePicker(upload)
  const items = (list.data?.items ?? []).filter(
    (e) => !(path === "/" && kernel.includes(`/${e.name}`)),
  )
  const total = list.data?.totalSize ?? 0
  return (
    <>
      <DropZone path={path} onFiles={writable && !why && list.isSuccess ? upload : undefined}>
        <FileCard>
          <FileBar whose={whose} path={path} onOpen={onOpen}>
            <GoTo files={files} onOpen={onOpen} />
            {writable ? (
              <>
                <WriteButton why={why} label={t("files.uploadFiles")} onClick={picker.open} />
                {picker.input}
              </>
            ) : null}
            <FolderMenu
              folder={writable && !why}
              edit={source ? t("files.edit", source.name) : undefined}
              onFolder={() => onDialog({ kind: "folder" })}
              onEdit={() => source && onDialog({ kind: "editor", source })}
            />
          </FileBar>
          {total > FILTERED || filter ? (
            <div className="px-3 py-2">
              <FilterField value={filter} onChange={setFilter} label={t("files.filter")} />
            </div>
          ) : null}
          {list.isPending ? (
            <div className="p-4">
              <LoadingRows label={t("files.loading")} />
            </div>
          ) : list.isError ? (
            <div className="p-4">
              <FolderProblem error={list.error} project={place.project} />
            </div>
          ) : items.length === 0 ? (
            <Say>{t(deferred ? "files.noMatch" : "files.empty")}</Say>
          ) : (
            <EntryTable
              place={place}
              files={files}
              path={path}
              entries={items}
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

function FolderMenu({
  folder,
  edit,
  onFolder,
  onEdit,
}: {
  folder: boolean
  /** The label that opens the editor of the object the folder is made from. */
  edit?: string
  onFolder: () => void
  onEdit: () => void
}) {
  const t = useT()
  if (!folder && !edit) return null
  return (
    <Menu>
      <MenuTrigger
        render={<Button variant="outline" size="icon-sm" aria-label={t("files.folderActions")} />}
      >
        <DotsThreeIcon aria-hidden="true" />
      </MenuTrigger>
      <MenuContent align="end">
        {folder ? (
          <MenuItem onClick={onFolder}>
            <FolderPlusIcon aria-hidden="true" />
            {t("files.newFolder")}
          </MenuItem>
        ) : null}
        {edit ? (
          <MenuItem onClick={onEdit}>
            <PencilSimpleIcon aria-hidden="true" />
            {edit}
          </MenuItem>
        ) : null}
      </MenuContent>
    </Menu>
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
