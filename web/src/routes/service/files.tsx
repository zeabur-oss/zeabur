import { useQuery } from "@tanstack/react-query"
import { lazy, Suspense, useState, type ReactNode } from "react"

import { toProblem } from "@/api/client"
import { filesQuery, type Place } from "@/api/files"
import { UploadProgress, type Upload } from "@/components/file-manager"
import { LoadingRows } from "@/components/page"
import { Problem } from "@/components/problem"
import { isRefusal } from "@/components/refused"
import { useT } from "@/i18n"
import { podRuns, shortPodName, type Service } from "@/model/service"
import { FileBar, Whose } from "@/routes/service/file-bar"
import { FileCard } from "@/routes/service/file-card"
import {
  DeleteDialog,
  FolderDialog,
  PodUploadDialog,
  RenameDialog,
} from "@/routes/service/file-dialogs"
import { FolderView } from "@/routes/service/file-list"
import {
  join,
  mountOf,
  nameOf,
  parentOf,
  startFolder,
  type Files,
  type Source,
} from "@/routes/service/file-paths"
import { NoTools, Notice, RefusedFiles, Stopped } from "@/routes/service/file-states"
import { MountTable, type Dialogs } from "@/routes/service/file-tables"
import { FileView } from "@/routes/service/file-view"

const DataEditor = lazy(() =>
  import("@/components/data-editor").then((m) => ({ default: m.DataEditor })),
)

/** All four are given, so going elsewhere clears the ones left out. */
export type FilePlace = Record<"pod" | "container" | "path" | "file", string | undefined>

/** The files in a service's replicas, as the program sees them. */
export function FilesTab({
  project,
  service,
  at,
  onGo,
}: {
  project: string
  service: Service
  at: FilePlace
  onGo: (place: FilePlace) => void
}) {
  const t = useT()
  const pods = [...service.pods.filter(podRuns), ...service.pods.filter((p) => !podRuns(p))]
  const pod = pods.find((p) => p.name === at.pod) ?? pods[0]
  const main = new Set(service.containers.filter((c) => !c.init).map((c) => c.name))
  const containers = (pod?.containers ?? []).filter((c) => main.size === 0 || main.has(c))
  const container = containers.find((c) => c === at.container) ?? containers[0]
  if (!pod || !container)
    return (
      <FileCard>
        <Notice title={t("files.notRunningTitle")}>
          <p>{t("files.notRunningBody")}</p>
        </Notice>
      </FileCard>
    )
  const running = pods.find((p) => podRuns(p) && p.name !== pod.name)
  return (
    <div className="@container flex min-w-0 flex-col gap-3">
      <Browser
        key={`${pod.name}/${container}`}
        project={project}
        pod={pod.name}
        container={container}
        service={service}
        at={at}
        stopped={
          containers.length > 1
            ? t("files.stoppedContainer", container)
            : pods.length > 1
              ? t("files.stoppedTitle", shortPodName(service, pod))
              : t("files.stoppedOnly")
        }
        running={
          running && {
            name: shortPodName(service, running),
            open: () => onGo({ ...at, pod: running.name }),
          }
        }
        whose={
          <Whose
            service={service}
            pods={pods}
            pod={pod}
            containers={containers}
            container={container}
            onPod={(name) => onGo({ ...at, pod: name })}
            onContainer={(name) =>
              onGo({ pod: pod.name, container: name, path: undefined, file: undefined })
            }
          />
        }
        onGo={onGo}
      />
    </div>
  )
}

function Browser({
  project,
  pod,
  container,
  service,
  at,
  stopped,
  running,
  whose,
  onGo,
}: {
  project: string
  pod: string
  container: string
  service: Service
  at: FilePlace
  /** The sentence for a replica or container that does not run. */
  stopped: string
  running?: { name: string; open: () => void }
  whose: ReactNode
  onGo: (place: FilePlace) => void
}) {
  const t = useT()
  const [waiting, setWaiting] = useState(false)
  // Kept here, so the editor stays open when the replica starts or stops meanwhile.
  const [editor, setEditor] = useState<Source>()
  const files = useQuery({
    ...filesQuery(project, pod, container),
    // A stopped container is read again until it runs; a starting debug container until it reads.
    refetchInterval: (q) => {
      const kind = q.state.data?.reader.kind
      if (kind === "notRunning") return 3000
      return waiting && kind === "none" ? 1500 : false
    },
  })
  const data = files.data
  const path = at.path ?? (data && startFolder(data, Boolean(service.dataStore)))
  const go = (next: string, file?: string) => onGo({ ...at, path: next, file })
  const open = (next: string) => {
    // A mount that is one file opens as the file.
    const file = data?.mounts.some((m) => m.path === next && m.file)
    return file ? go(parentOf(next), nameOf(next)) : go(next)
  }
  const framed = (children: ReactNode) => (
    <FileCard>
      <FileBar whose={whose} path={path} onOpen={open} />
      {children}
    </FileCard>
  )
  const body = () => {
    if (files.isPending)
      return framed(
        <div className="p-4">
          <LoadingRows label={t("files.loading")} />
        </div>,
      )
    if (!data || path === undefined) {
      const problem = toProblem(files.error)
      return framed(
        <div className="p-4">
          {isRefusal(problem) ? (
            <RefusedFiles project={project} problem={problem} />
          ) : (
            <Problem problem={problem} />
          )}
        </div>,
      )
    }
    if (data.reader.kind === "notRunning")
      return framed(<Stopped files={data} title={stopped} running={running} onEdit={setEditor} />)
    const place: Place = { project, pod, container, via: data.reader.via ?? undefined }
    if (data.reader.kind === "none")
      return framed(
        <NoTools
          place={place}
          files={data}
          waiting={waiting}
          onWaiting={() => setWaiting(true)}
          onEdit={setEditor}
        />,
      )
    return (
      <Opened
        place={place}
        files={data}
        path={path}
        file={at.file}
        whose={whose}
        onOpen={open}
        onFile={(name) => go(path, name)}
        onEdit={setEditor}
      />
    )
  }
  return (
    <>
      {body()}
      {editor ? (
        <Suspense fallback={null}>
          <DataEditor
            project={project}
            kind={editor.kind}
            name={editor.name}
            onClose={() => setEditor(undefined)}
          />
        </Suspense>
      ) : null}
    </>
  )
}

function Opened({
  place,
  files,
  path,
  file,
  whose,
  onOpen,
  onFile,
  onEdit,
}: {
  place: Place
  files: Files
  path: string
  file?: string
  whose: ReactNode
  onOpen: (path: string) => void
  onFile: (name: string) => void
  onEdit: (source: Source) => void
}) {
  const t = useT()
  const [dialog, setDialog] = useState<Exclude<Dialogs, { kind: "editor" }>>()
  const [uploads, setUploads] = useState<Upload[]>([])
  return (
    <>
      {place.via ? (
        <p className="px-1 type-meta text-secondary">{t("files.viaDebug", place.via)}</p>
      ) : null}
      {uploads.length > 0 ? (
        <UploadProgress uploads={uploads} onDismiss={() => setUploads([])} />
      ) : null}
      {place.via && mountOf(files.mounts, path)?.kind === "image" ? (
        // The debug container has its own files, so only the volumes are the replica's.
        <FileCard>
          <FileBar whose={whose} path={path} onOpen={onOpen} />
          <MountTable
            mounts={files.mounts.filter((m) => m.kind !== "image")}
            onOpen={(mount) => () => onOpen(mount.path)}
          />
        </FileCard>
      ) : file ? (
        <FileView
          key={join(path, file)}
          place={place}
          files={files}
          path={join(path, file)}
          whose={whose}
          onOpen={onOpen}
          onEdit={onEdit}
        />
      ) : (
        <FolderView
          key={path}
          place={place}
          files={files}
          path={path}
          whose={whose}
          onOpen={onOpen}
          onFile={onFile}
          onDialog={(next) => (next.kind === "editor" ? onEdit(next.source) : setDialog(next))}
        />
      )}
      {dialog ? (
        <FileDialog
          dialog={dialog}
          place={place}
          files={files}
          path={path}
          onClose={() => setDialog(undefined)}
          onProgress={setUploads}
        />
      ) : null}
    </>
  )
}

/** The dialog a folder's action opened. */
function FileDialog({
  dialog,
  place,
  files,
  path,
  onClose,
  onProgress,
}: {
  dialog: Exclude<Dialogs, { kind: "editor" }>
  place: Place
  files: Files
  path: string
  onClose: () => void
  onProgress: (uploads: Upload[]) => void
}) {
  switch (dialog.kind) {
    case "rename":
      return <RenameDialog place={place} path={dialog.path} onClose={onClose} />
    case "delete":
      return (
        <DeleteDialog
          place={place}
          files={files}
          entry={dialog.entry}
          path={dialog.path}
          onClose={onClose}
        />
      )
    case "folder":
      return <FolderDialog place={place} files={files} folder={path} onClose={onClose} />
    case "upload":
      return (
        <PodUploadDialog
          place={place}
          files={files}
          folder={path}
          chosen={dialog.files}
          onClose={onClose}
          onProgress={onProgress}
        />
      )
  }
}
