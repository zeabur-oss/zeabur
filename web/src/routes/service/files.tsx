import { useQuery } from "@tanstack/react-query"
import { lazy, Suspense, useDeferredValue, useState } from "react"
import CubeIcon from "~icons/ph/cube"
import DownloadSimpleIcon from "~icons/ph/download-simple"
import EyeIcon from "~icons/ph/eye"
import LockSimpleIcon from "~icons/ph/lock-simple"
import PencilSimpleIcon from "~icons/ph/pencil-simple"
import WarningFillIcon from "~icons/ph/warning-fill"

import { toProblem, type Problem as ProblemBody, type Schemas } from "@/api/client"
import { filesQuery, listQuery, previewQuery, type Place } from "@/api/files"
import { debugQuery, terminalAccessQuery } from "@/api/queries"
import { Hint } from "@/components/bits"
import { PreviewBody, UploadProgress, WriteActions, type Upload } from "@/components/file-manager"
import { FilterField } from "@/components/filter-field"
import { LoadingRows } from "@/components/page"
import { useGateReason, useHereGate } from "@/components/gate"
import { usePlanner } from "@/components/plan/planner"
import { Problem } from "@/components/problem"
import { isRefusal, permission, Refused } from "@/components/refused"
import { YamlBlock } from "@/components/yaml"
import { Alert, AlertDescription } from "@zeabur-oss/design-system/components/alert"
import { Button } from "@zeabur-oss/design-system/components/button"
import { Card } from "@zeabur-oss/design-system/components/card"
import { Select } from "@zeabur-oss/design-system/components/select"
import { useT } from "@/i18n"
import type { Service } from "@/model/service"
import { MountTable, FolderHeader, type Dialogs, EntryTable } from "@/routes/service/file-tables"
import {
  FilePreview,
  FolderDialog,
  RenameDialog,
  DeleteDialog,
  PodUploadDialog,
} from "@/routes/service/file-dialogs"
import { type Files, type Mount, contentUrl, nameOf, mountOf } from "@/routes/service/file-paths"

const DataEditor = lazy(() =>
  import("@/components/data-editor").then((m) => ({ default: m.DataEditor })),
)

const kernel = ["/proc", "/sys", "/dev"]

/** The files in a service's replicas, one container at a time. */
export function ReplicaFiles({
  project,
  service,
  first,
}: {
  project: string
  service: Service
  /** The replica to show first. */
  first: string
}) {
  const t = useT()
  const [asked, setAsked] = useState(first)
  const pods = [
    ...service.pods.filter((p) => p.phase === "Running"),
    ...service.pods.filter((p) => p.phase !== "Running"),
  ]
  const pod = pods.find((p) => p.name === asked) ?? pods[0]
  const main = new Set(service.containers.filter((c) => !c.init).map((c) => c.name))
  const containers = (pod?.containers ?? []).filter((c) => main.size === 0 || main.has(c))
  const [chosen, setChosen] = useState<string>()
  const container = containers.find((c) => c === chosen) ?? containers[0]
  if (!pod || !container) return <NotRunning />
  return (
    <div className="flex flex-col gap-4">
      {pods.length > 1 || containers.length > 1 ? (
        <div className="flex flex-wrap items-center gap-2">
          {pods.length > 1 ? (
            <Select
              size="sm"
              value={pod.name}
              items={pods.map((p) => ({ value: p.name, label: p.name }))}
              onValueChange={setAsked}
              aria-label={t("files.replica")}
              translate="no"
            />
          ) : null}
          {containers.length > 1 ? (
            <Select
              size="sm"
              value={container}
              items={containers.map((c) => ({ value: c, label: c }))}
              onValueChange={setChosen}
              aria-label={t("files.container")}
              translate="no"
            />
          ) : null}
        </div>
      ) : null}
      <Browser
        key={`${pod.name}/${container}`}
        project={project}
        pod={pod.name}
        container={container}
      />
    </div>
  )
}

function NotRunning() {
  const t = useT()
  return (
    <div className="flex flex-col gap-1.5 rounded-xl border border-dashed px-4 py-3 text-sm">
      <p className="font-medium">{t("files.notRunningTitle")}</p>
      <p className="text-muted-foreground">{t("files.notRunningBody")}</p>
    </div>
  )
}

function Browser({ project, pod, container }: { project: string; pod: string; container: string }) {
  const t = useT()
  const [waiting, setWaiting] = useState(false)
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
  if (files.isPending) return <LoadingRows label={t("files.loading")} />
  if (files.isError) {
    const problem = toProblem(files.error)
    if (isRefusal(problem)) return <RefusedFiles project={project} problem={problem} />
    return <Problem problem={problem} />
  }
  const data = files.data
  if (data.reader.kind === "notRunning" || editor)
    return <Stopped project={project} files={data} editor={editor} onEdit={setEditor} />
  const place: Place = { project, pod, container, via: data.reader.via ?? undefined }
  if (data.reader.kind === "none")
    return (
      <div className="flex flex-col gap-4">
        <NoTools place={place} files={data} waiting={waiting} onWaiting={() => setWaiting(true)} />
        <Card variant="list">
          <FolderHeader mounts={data.mounts} onOpen={() => undefined} />
          <MountTable files={data} onOpen={undefined} />
        </Card>
      </div>
    )
  return <Folders place={place} files={data} />
}

/** A ConfigMap or Secret behind a mount. */
type Source = { kind: "ConfigMap" | "Secret"; name: string }

/**
 * A container that is not running: its mounts, and the ConfigMaps and Secrets behind them. The
 * editor stays open over this view even when the container starts meanwhile.
 */
function Stopped({
  project,
  files,
  editor,
  onEdit,
}: {
  project: string
  files: Files
  editor?: Source
  onEdit: (source?: Source) => void
}) {
  const t = useT()
  const sources = [
    ...new Map(
      files.mounts.flatMap((m) =>
        (m.kind === "configMap" || m.kind === "secret") && m.object
          ? [[`${m.kind}/${m.object}`, { secret: m.kind === "secret", name: m.object }] as const]
          : [],
      ),
    ).values(),
  ]
  return (
    <div className="flex flex-col gap-4">
      <div className="flex flex-col items-start gap-3 rounded-xl border border-dashed px-4 py-3 text-sm">
        <p className="font-medium">
          {files.reader.reason
            ? t("files.stoppedTitleWhy", files.container, files.reader.reason)
            : t("files.stoppedTitle", files.container)}
        </p>
        <p className="max-w-prose text-muted-foreground">{t("files.stoppedBody")}</p>
        {sources.length > 0 ? (
          <div className="flex flex-wrap gap-2">
            {sources.map(({ secret, name }) => (
              <Button
                key={`${secret}/${name}`}
                variant="outline"
                size="sm"
                onClick={() => onEdit({ kind: secret ? "Secret" : "ConfigMap", name })}
              >
                {secret ? (
                  <EyeIcon aria-hidden="true" data-icon="inline-start" />
                ) : (
                  <PencilSimpleIcon aria-hidden="true" data-icon="inline-start" />
                )}
                {secret ? t("files.reveal", name) : t("files.edit", name)}
              </Button>
            ))}
          </div>
        ) : null}
      </div>
      <Card variant="list">
        <FolderHeader mounts={files.mounts} onOpen={() => undefined} />
        <MountTable files={files} onOpen={undefined} />
      </Card>
      {editor ? (
        <Suspense fallback={null}>
          <DataEditor
            project={project}
            kind={editor.kind}
            name={editor.name}
            onClose={() => onEdit(undefined)}
          />
        </Suspense>
      ) : null}
    </div>
  )
}

function RefusedFiles({ project, problem }: { project: string; problem: ProblemBody }) {
  const t = useT()
  const exec = problem.denied?.resource === "pods/exec"
  const access = useQuery({ ...terminalAccessQuery(project), enabled: exec })
  return (
    <Refused refusal={problem} what={t("files.refusedWhat")}>
      {exec ? (
        <>
          <p className="text-sm text-muted-foreground">{t("files.refusedRbac")}</p>
          <YamlBlock yaml={access.data?.yaml ?? ""} label={t("files.roleLabel")} />
        </>
      ) : null}
    </Refused>
  )
}

/** The image has no tar: its volumes can be read through a debug container that mounts them. */
function NoTools({
  place,
  files,
  waiting,
  onWaiting,
}: {
  place: Place
  files: Files
  waiting: boolean
  onWaiting: () => void
}) {
  const t = useT()
  const debug = useQuery({
    ...debugQuery(place.project, place.pod, place.container),
    enabled: waiting,
    refetchInterval: (q) => (waiting && !q.state.data?.problem ? 1500 : false),
  })
  const { plan, dialog } = usePlanner(place.project, onWaiting, true)
  const problem = waiting ? (debug.data?.problem ?? undefined) : undefined
  const may = files.reader.canAddDebugContainer !== false
  const start = () =>
    plan({
      title: t("files.addDebug"),
      changes: [{ op: "debugContainer", pod: place.pod, container: place.container }],
      quiet: true,
    })
  return (
    <div className="flex flex-col items-start gap-3 rounded-xl border border-dashed px-4 py-3 text-sm">
      <p className="font-medium">{t("files.noToolsTitle")}</p>
      <p className="max-w-prose text-muted-foreground">{t("files.noToolsBody")}</p>
      {problem ? <Problem problem={problem} /> : null}
      {!may ? (
        <Refused
          refusal="hint"
          what={t("files.addDebugWhat")}
          missing={[permission("patch", "pods/ephemeralcontainers")]}
          line
        />
      ) : waiting && !problem ? (
        <output className="text-muted-foreground">{t("files.debugStarting")}</output>
      ) : (
        <>
          <p className="max-w-prose text-muted-foreground">{t("files.addDebugBody")}</p>
          <Button variant="outline" size="sm" onClick={start}>
            <CubeIcon aria-hidden="true" data-icon="inline-start" />
            {t("files.addDebug")}
          </Button>
        </>
      )}
      {dialog}
    </div>
  )
}

function Folders({ place, files }: { place: Place; files: Files }) {
  const t = useT()
  const [path, setPath] = useState<string>()
  const [filter, setFilter] = useState("")
  const [dialog, setDialog] = useState<Dialogs>()
  const [uploads, setUploads] = useState<Upload[]>([])
  const open = (next: string | undefined) => {
    setFilter("")
    setPath(next)
  }
  const close = () => setDialog(undefined)
  return (
    <div className="flex min-w-0 flex-col gap-3">
      {place.via ? (
        <p className="text-sm text-muted-foreground">
          {t("files.viaDebug")}{" "}
          <span className="font-mono" translate="no">
            {place.via}
          </span>
        </p>
      ) : null}
      {uploads.length > 0 ? (
        <UploadProgress uploads={uploads} onDismiss={() => setUploads([])} />
      ) : null}
      {path === undefined ? (
        <Card variant="list">
          <FolderHeader mounts={files.mounts} onOpen={open} />
          <MountTable files={files} onOpen={open} />
        </Card>
      ) : (
        <Opened
          place={place}
          files={files}
          path={path}
          filter={filter}
          onFilter={setFilter}
          onOpen={open}
          onDialog={setDialog}
        />
      )}
      {dialog?.kind === "preview" ? (
        <FilePreview place={place} path={dialog.path} onClose={close} />
      ) : dialog?.kind === "rename" ? (
        <RenameDialog place={place} path={dialog.path} onClose={close} />
      ) : dialog?.kind === "delete" ? (
        <DeleteDialog
          place={place}
          files={files}
          entry={dialog.entry}
          path={dialog.path}
          onClose={close}
        />
      ) : dialog?.kind === "folder" && path !== undefined ? (
        <FolderDialog place={place} files={files} folder={path} onClose={close} />
      ) : dialog?.kind === "upload" && path !== undefined ? (
        <PodUploadDialog
          place={place}
          files={files}
          folder={path}
          chosen={dialog.files}
          onClose={close}
          onProgress={setUploads}
        />
      ) : dialog?.kind === "editor" ? (
        <Suspense fallback={null}>
          <DataEditor
            project={place.project}
            kind={dialog.editor}
            name={dialog.name}
            onClose={close}
          />
        </Suspense>
      ) : null}
    </div>
  )
}

/** A folder, or the file a mount is when what it mounts is one file. */
function Opened(props: Parameters<typeof Folder>[0]) {
  const mount = mountOf(props.files.mounts, props.path)
  if (mount?.file && mount.path === props.path)
    return (
      <MountedFile
        place={props.place}
        files={props.files}
        mount={mount}
        onOpen={props.onOpen}
        onDialog={props.onDialog}
      />
    )
  return <Folder {...props} />
}

/** A mount that is one file: the file itself, read-only. A Secret's stays behind its reveal. */
function MountedFile({
  place,
  files,
  mount,
  onOpen,
  onDialog,
}: {
  place: Place
  files: Files
  mount: Mount
  onOpen: (path: string | undefined) => void
  onDialog: (dialog: Dialogs) => void
}) {
  const t = useT()
  const name = nameOf(mount.path)
  const secret = mount.kind === "secret"
  const download = secret ? undefined : (
    <Button
      variant="outline"
      size="sm"
      render={<a href={contentUrl(place, mount.path)} download={name} />}
    >
      <DownloadSimpleIcon aria-hidden="true" data-icon="inline-start" />
      {t("files.download")}
    </Button>
  )
  return (
    <Card variant="list">
      <FolderHeader mounts={files.mounts} path={mount.path} onOpen={onOpen} actions={download} />
      <MountNotice mount={mount} onDialog={onDialog} />
      {secret ? null : <MountedText place={place} path={mount.path} />}
    </Card>
  )
}

function MountedText({ place, path }: { place: Place; path: string }) {
  const preview = useQuery(previewQuery(place, path))
  return (
    <div className="p-4">
      <PreviewBody name={nameOf(path)} preview={preview} />
    </div>
  )
}

function Folder({
  place,
  files,
  path,
  filter,
  onFilter,
  onOpen,
  onDialog,
}: {
  place: Place
  files: Files
  path: string
  filter: string
  onFilter: (value: string) => void
  onOpen: (path: string | undefined) => void
  onDialog: (dialog: Dialogs) => void
}) {
  const t = useT()
  const deferred = useDeferredValue(filter)
  const list = useQuery({
    ...listQuery(place, path, deferred),
    placeholderData: (previous) => previous,
  })
  const mount = mountOf(files.mounts, path)
  const writable = mount !== undefined && !mount.readOnly
  const role = useGateReason()(useHereGate("openTerminal"))
  const why = writable ? role : t("files.readOnly")
  const items = (list.data?.items ?? []).filter(
    (e) => !(path === "/" && kernel.includes(`/${e.name}`)),
  )
  const total = list.data?.totalSize ?? 0
  const capped = Boolean(list.data && (list.data.more || items.length < total))
  const actions = (
    <>
      <WriteActions
        why={why}
        onFolder={() => onDialog({ kind: "folder" })}
        onFiles={(files) => onDialog({ kind: "upload", files })}
      />
    </>
  )
  return (
    <Card variant="list">
      <FolderHeader mounts={files.mounts} path={path} onOpen={onOpen} actions={actions} />
      {mount ? <MountNotice mount={mount} onDialog={onDialog} /> : null}
      {total > 12 || filter ? (
        <div className="flex flex-wrap items-center gap-x-3 gap-y-1.5 px-4 py-2">
          <FilterField value={filter} onChange={onFilter} label={t("files.filter")} />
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
      ) : (
        <EntryTable
          place={place}
          files={files}
          mount={mount}
          path={path}
          entries={items}
          onOpen={onOpen}
          onDialog={onDialog}
        />
      )}
      {list.data && items.length > 0 ? (
        <div className="flex flex-wrap items-center gap-x-3 gap-y-1 px-4 py-2 type-meta text-muted-foreground">
          {capped ? (
            <Capped list={list.data} shown={items.length} />
          ) : (
            <span>{t("files.items", items.length)}</span>
          )}
        </div>
      ) : null}
    </Card>
  )
}

function Capped({ list, shown }: { list?: Schemas.FileList; shown: number }) {
  const t = useT()
  if (!list) return null
  return (
    <span className="flex items-center gap-1 type-meta text-muted-foreground">
      {list.more
        ? t("files.shownOfMore", shown, list.totalSize)
        : t("files.shownOf", shown, list.totalSize)}
      <Hint label={t("files.shownOfHint", list.items.length)}>
        {t("files.shownOfHint", list.items.length)}
      </Hint>
    </span>
  )
}

function FolderProblem({ error, project }: { error: unknown; project: string }) {
  const problem = toProblem(error)
  if (isRefusal(problem)) return <RefusedFiles project={project} problem={problem} />
  return <Problem problem={problem} />
}

/** One line under the path where the volume changes what the tab may do. */
function MountNotice({ mount, onDialog }: { mount: Mount; onDialog: (dialog: Dialogs) => void }) {
  const t = useT()
  const object = mount.object ?? undefined
  if ((mount.kind === "configMap" || mount.kind === "secret") && object) {
    const secret = mount.kind === "secret"
    return (
      <div className="flex flex-wrap items-center gap-x-3 gap-y-1.5 bg-muted/40 px-4 py-2.5 text-sm">
        <LockSimpleIcon aria-hidden="true" className="size-4 shrink-0 text-muted-foreground" />
        <span className="min-w-0 flex-1">
          {secret ? t("files.secretNotice", object) : t("files.configMapNotice", object)}
        </span>
        <Button
          variant="outline"
          size="sm"
          onClick={() =>
            onDialog({ kind: "editor", editor: secret ? "Secret" : "ConfigMap", name: object })
          }
        >
          {secret ? (
            <EyeIcon aria-hidden="true" data-icon="inline-start" />
          ) : (
            <PencilSimpleIcon aria-hidden="true" data-icon="inline-start" />
          )}
          {secret ? t("files.reveal", object) : t("files.edit", object)}
        </Button>
      </div>
    )
  }
  const lost = mount.readOnly
    ? undefined
    : mount.kind === "image"
      ? t("files.imageNotice")
      : mount.lost
        ? t("files.emptyDirNotice")
        : undefined
  if (!lost) return null
  return (
    <div className="px-4 py-2.5">
      <Alert variant="warn" role="note">
        <WarningFillIcon aria-hidden="true" />
        <AlertDescription>{lost}</AlertDescription>
      </Alert>
    </div>
  )
}
