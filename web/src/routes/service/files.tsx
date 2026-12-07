import { useQuery } from "@tanstack/react-query"
import { lazy, Suspense, useDeferredValue, useState, type ReactNode } from "react"
import ClockCountdownIcon from "~icons/ph/clock-countdown"
import CubeIcon from "~icons/ph/cube"
import DotsThreeIcon from "~icons/ph/dots-three"
import DownloadSimpleIcon from "~icons/ph/download-simple"
import EyeIcon from "~icons/ph/eye"
import FileIcon from "~icons/ph/file"
import FolderIcon from "~icons/ph/folder"
import GearIcon from "~icons/ph/gear"
import HardDrivesIcon from "~icons/ph/hard-drives"
import LinkSimpleIcon from "~icons/ph/link-simple"
import LockSimpleIcon from "~icons/ph/lock-simple"
import PencilSimpleIcon from "~icons/ph/pencil-simple"
import TrashIcon from "~icons/ph/trash"
import WarningFillIcon from "~icons/ph/warning-fill"

import { toProblem, type Problem as ProblemBody, type Schemas } from "@/api/client"
import * as zeabur from "@/api/zeabur"
import { filesQuery, listQuery, previewQuery, refreshFiles, type Place } from "@/api/files"
import { debugQuery, terminalAccessQuery } from "@/api/queries"
import { Ago, Hint } from "@/components/bits"
import {
  cell,
  Confirm,
  Crumbs,
  EntryTableHead,
  FileTableHead,
  NameDialog,
  opener,
  Preview,
  PreviewBody,
  putBytes,
  row,
  UploadDialog,
  UploadProgress,
  useSize,
  useWrite,
  WriteActions,
  type Crumb,
  type Upload,
} from "@/components/file-manager"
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
import { Menu, MenuContent, MenuItem, MenuTrigger } from "@zeabur-oss/design-system/components/menu"
import { Select } from "@zeabur-oss/design-system/components/select"
import { Tooltip } from "@zeabur-oss/design-system/components/tooltip"
import { useT, type Translate } from "@/i18n"
import { cn } from "@/lib/utils"
import type { Service } from "@/model/service"

const DataEditor = lazy(() =>
  import("@/components/data-editor").then((m) => ({ default: m.DataEditor })),
)

type Files = Schemas.Files
type Mount = Schemas.FileMount
type Entry = Schemas.FileEntry
type Kind = Schemas.FileMountKind

/** The container and reader of a place, as the files endpoints take them. */
const reader = (p: Place) => ({
  ...(p.container ? { container: p.container } : {}),
  ...(p.via ? { via: p.via } : {}),
})

const contentUrl = (p: Place, path: string) =>
  zeabur.getDownloadFileUrl(p.project, p.pod, { ...reader(p), path })

const join = (folder: string, name: string) => (folder === "/" ? `/${name}` : `${folder}/${name}`)
const parentOf = (path: string) => path.slice(0, path.lastIndexOf("/")) || "/"
const nameOf = (path: string) => path.slice(path.lastIndexOf("/") + 1)
const within = (path: string, folder: string) =>
  folder === "/" || path === folder || path.startsWith(`${folder}/`)

/** The mount a path is in: the deepest that holds it. */
function mountOf(mounts: Mount[], path: string): Mount | undefined {
  return mounts
    .filter((m) => within(path, m.path))
    .reduce<Mount | undefined>((a, m) => (!a || m.path.length > a.path.length ? m : a), undefined)
}

/** A mount point, or a folder that holds one, stays where the pod mounts it. */
const holdsMount = (mounts: Mount[], path: string) =>
  path === "/" || mounts.some((m) => m.path !== "/" && within(m.path, path))

const kernel = ["/proc", "/sys", "/dev"]

const isoOf = (seconds: number) => new Date(seconds * 1000).toISOString()

export function FilesTab({
  project,
  service,
  pod: asked,
  onPodChange,
}: {
  project: string
  service: Service
  pod?: string
  onPodChange: (pod?: string) => void
}) {
  const t = useT()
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
              onValueChange={(value) => onPodChange(value)}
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

const kindIcon: Record<Kind, typeof HardDrivesIcon> = {
  claim: HardDrivesIcon,
  configMap: GearIcon,
  secret: LockSimpleIcon,
  emptyDir: ClockCountdownIcon,
  image: CubeIcon,
  other: FolderIcon,
}

/** What a mount keeps: read-only, lost when replaced or on restart, or nothing to say. */
function keeps(t: Translate, mount: Mount): string | undefined {
  if (mount.readOnly) return t("files.readOnly")
  if (mount.lost === "replaced") return t("files.lostOnReplace")
  if (mount.lost === "restart") return t("files.lostOnRestart")
  return undefined
}

/** The first level: the volumes, then the image's own files. */
function MountTable({ files, onOpen }: { files: Files; onOpen?: (path: string) => void }) {
  const t = useT()
  const viaDebug = files.reader.kind === "debugContainer"
  return (
    <table className="w-full text-sm max-sm:block" aria-label={t("files.volumes")}>
      <FileTableHead />
      <tbody className="divide-y max-sm:block">
        {files.mounts.map((mount) => {
          const Icon = kindIcon[mount.kind]
          const unreachable = viaDebug && mount.kind === "image"
          const open = onOpen && !unreachable ? () => onOpen(mount.path) : undefined
          const label = (
            <>
              <Icon aria-hidden="true" className="size-4 shrink-0 text-muted-foreground" />
              <span className="truncate font-mono" translate="no">
                {mount.path}
              </span>
            </>
          )
          return (
            <tr key={mount.path} className={row}>
              <td className={`${cell} max-w-0 sm:pl-4 max-sm:w-full max-sm:max-w-none`}>
                {open ? (
                  <button type="button" onClick={open} className={opener}>
                    {label}
                  </button>
                ) : (
                  <span className="flex min-w-0 items-center gap-2 text-muted-foreground">
                    {label}
                  </span>
                )}
              </td>
              <td className={`${cell} text-muted-foreground sm:whitespace-nowrap`}>
                <Tooltip content={t(`files.kindHint.${mount.kind}`)}>
                  <span className="cursor-help">{t(`files.kind.${mount.kind}`)}</span>
                </Tooltip>
                {mount.object || mount.subPath ? (
                  <span className="font-mono" translate="no">
                    {" "}
                    {[mount.object, mount.subPath].filter(Boolean).join("/")}
                  </span>
                ) : null}
              </td>
              <td
                className={`${cell} sm:pr-4 text-right text-muted-foreground sm:whitespace-nowrap max-sm:text-left`}
              >
                {unreachable
                  ? t("files.imageUnreachable")
                  : files.reader.kind === "none"
                    ? t("files.notListed")
                    : keeps(t, mount)}
              </td>
            </tr>
          )
        })}
      </tbody>
    </table>
  )
}

/** The path as a breadcrumb, starting at the volumes; above a mount is not its business. */
function FolderHeader({
  mounts,
  path,
  onOpen,
  actions,
}: {
  mounts: Mount[]
  path?: string
  onOpen: (path: string | undefined) => void
  actions?: ReactNode
}) {
  const t = useT()
  const crumbs: Crumb<string | undefined>[] = [
    { at: undefined, label: t("files.volumes"), plain: true },
  ]
  const mount = path === undefined ? undefined : mountOf(mounts, path)
  if (path !== undefined && mount) {
    crumbs.push({ at: mount.path, label: mount.path })
    let at = mount.path
    for (const part of path.slice(mount.path.length).split("/").filter(Boolean)) {
      at = join(at, part)
      crumbs.push({ at, label: part })
    }
  }
  return <Crumbs crumbs={crumbs} onOpen={onOpen} actions={actions} />
}

type Dialogs =
  | { kind: "preview"; path: string }
  | { kind: "rename"; entry: Entry; path: string }
  | { kind: "delete"; entry: Entry; path: string }
  | { kind: "folder" }
  | { kind: "upload"; files: File[] }
  | { kind: "editor"; editor: "ConfigMap" | "Secret"; name: string }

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

function EntryIcon({ entry }: { entry: Entry }) {
  const Icon = entry.type === "directory" ? FolderIcon : entry.link ? LinkSimpleIcon : FileIcon
  return (
    <Icon
      aria-hidden="true"
      className={cn(
        "size-4 shrink-0",
        entry.type === "directory" ? "text-foreground" : "text-muted-foreground",
      )}
    />
  )
}

function EntryTable({
  place,
  files,
  mount,
  path,
  entries,
  onOpen,
  onDialog,
}: {
  place: Place
  files: Files
  mount?: Mount
  path: string
  entries: Entry[]
  onOpen: (path: string) => void
  onDialog: (dialog: Dialogs) => void
}) {
  const t = useT()
  const size = useSize()
  const secret = mount?.kind === "secret"
  if (entries.length === 0)
    return <p className="px-4 py-6 text-sm text-muted-foreground">{t("files.empty")}</p>
  return (
    <table className="w-full text-sm max-sm:block sm:table-fixed" aria-label={path}>
      <EntryTableHead />
      <tbody className="divide-y max-sm:block">
        {entries.map((entry) => {
          const full = join(path, entry.name)
          const directory = entry.type === "directory"
          const file = entry.type === "file"
          const label = (
            <>
              <EntryIcon entry={entry} />
              <span className="truncate font-mono" translate="no">
                {entry.name}
              </span>
            </>
          )
          const open = directory
            ? () => onOpen(full)
            : file && !secret
              ? () => onDialog({ kind: "preview", path: full })
              : undefined
          return (
            <tr key={entry.name} className={row}>
              <td className={`${cell} sm:pl-4 max-sm:w-full`}>
                {open ? (
                  <button type="button" onClick={open} className={opener}>
                    {label}
                  </button>
                ) : (
                  <span className="flex min-w-0 items-center gap-2">{label}</span>
                )}
              </td>
              <td className={`${cell} text-right text-muted-foreground tabular-nums`}>
                {secret ? (
                  <span className="type-meta">{t("files.hidden")}</span>
                ) : entry.size === undefined || entry.size === null || directory ? (
                  "—"
                ) : (
                  size(entry.size)
                )}
              </td>
              <td className={`${cell} text-muted-foreground`}>
                <Ago iso={isoOf(entry.modified)} />
              </td>
              <td className={`${cell} sm:pr-4 text-right max-sm:ml-auto`}>
                <RowMenu
                  place={place}
                  files={files}
                  mount={mount}
                  entry={entry}
                  path={full}
                  onDialog={onDialog}
                />
              </td>
            </tr>
          )
        })}
      </tbody>
    </table>
  )
}

function RowMenu({
  place,
  files,
  mount,
  entry,
  path,
  onDialog,
}: {
  place: Place
  files: Files
  mount?: Mount
  entry: Entry
  path: string
  onDialog: (dialog: Dialogs) => void
}) {
  const t = useT()
  if (mount?.kind === "secret") return null
  const file = entry.type === "file"
  const fixed = !mount || mount.readOnly || holdsMount(files.mounts, path)
  if (!file && fixed) return null
  return (
    <Menu>
      <MenuTrigger
        render={
          <Button variant="ghost" size="icon-xs" aria-label={t("files.actionsFor", entry.name)} />
        }
      >
        <DotsThreeIcon aria-hidden="true" />
      </MenuTrigger>
      <MenuContent align="end">
        {file ? (
          <>
            <MenuItem onClick={() => onDialog({ kind: "preview", path })}>
              <EyeIcon aria-hidden="true" />
              {t("files.preview")}
            </MenuItem>
            <MenuItem render={<a href={contentUrl(place, path)} download={entry.name} />}>
              <DownloadSimpleIcon aria-hidden="true" />
              {t("files.download")}
            </MenuItem>
          </>
        ) : null}
        {fixed ? null : (
          <>
            <MenuItem onClick={() => onDialog({ kind: "rename", entry, path })}>
              <PencilSimpleIcon aria-hidden="true" />
              {t("files.rename")}
            </MenuItem>
            <MenuItem onClick={() => onDialog({ kind: "delete", entry, path })}>
              <TrashIcon aria-hidden="true" />
              {t("files.delete")}
            </MenuItem>
          </>
        )}
      </MenuContent>
    </Menu>
  )
}

function FilePreview({
  place,
  path,
  onClose,
}: {
  place: Place
  path: string
  onClose: () => void
}) {
  const preview = useQuery(previewQuery(place, path))
  return (
    <Preview
      name={nameOf(path)}
      path={path}
      href={contentUrl(place, path)}
      preview={preview}
      onClose={onClose}
    />
  )
}

/** Runs a write once, then reads the pod's files again. */
const usePodWrite = (place: Place, onDone: () => void) =>
  useWrite(() => refreshFiles(place.project, place.pod), onDone)

function LostWarning({ mount }: { mount?: Mount }) {
  const t = useT()
  if (!mount?.lost) return null
  return (
    <Alert variant="warn" role="note">
      <WarningFillIcon aria-hidden="true" />
      <AlertDescription>
        {mount.kind === "image" ? t("files.imageNotice") : t("files.emptyDirNotice")}
      </AlertDescription>
    </Alert>
  )
}

function FolderDialog({
  place,
  files,
  folder,
  onClose,
}: {
  place: Place
  files: Files
  folder: string
  onClose: () => void
}) {
  const t = useT()
  return (
    <NameDialog
      title={t("files.newFolder")}
      action={t("files.create")}
      label={t("files.folderName")}
      folder={folder}
      refresh={() => refreshFiles(place.project, place.pod)}
      onSave={(name) =>
        zeabur.makeFolder(place.project, place.pod, {
          container: place.container,
          via: place.via,
          path: join(folder, name),
        })
      }
      onClose={onClose}
    >
      <LostWarning mount={mountOf(files.mounts, folder)} />
    </NameDialog>
  )
}

function RenameDialog({
  place,
  path,
  onClose,
}: {
  place: Place
  path: string
  onClose: () => void
}) {
  const t = useT()
  const old = nameOf(path)
  return (
    <NameDialog
      title={t("files.renameTitle", old)}
      action={t("files.rename")}
      label={t("files.newName")}
      initial={old}
      folder={parentOf(path)}
      refresh={() => refreshFiles(place.project, place.pod)}
      onSave={(name) =>
        zeabur.renameFile(place.project, place.pod, {
          container: place.container,
          via: place.via,
          path,
          name,
        })
      }
      onClose={onClose}
    />
  )
}

function DeleteDialog({
  place,
  files,
  entry,
  path,
  onClose,
}: {
  place: Place
  files: Files
  entry: Entry
  path: string
  onClose: () => void
}) {
  const t = useT()
  const size = useSize()
  const mount = mountOf(files.mounts, path)
  const { busy, problem, run } = usePodWrite(place, onClose)
  const directory = entry.type === "directory"
  const what = directory
    ? t("files.deleteFolder", entry.name)
    : t("files.deleteFile", entry.name, entry.size ? size(entry.size) : "")
  return (
    <Confirm
      title={t("files.deleteTitle", entry.name)}
      action={t("files.deleteConfirm", entry.name)}
      destructive
      busy={busy}
      problem={problem}
      onClose={onClose}
      onConfirm={() =>
        void run(
          async () =>
            await zeabur.deleteFile(place.project, place.pod, {
              container: place.container,
              via: place.via,
              path,
            }),
        )
      }
    >
      <Alert variant="warn" role="note">
        <WarningFillIcon aria-hidden="true" />
        <AlertDescription>
          {what}{" "}
          {mount?.kind === "claim" && mount.object
            ? t("files.deleteClaim", mount.object)
            : t("files.deleteForever")}
        </AlertDescription>
      </Alert>
      <dl className="grid grid-cols-pairs gap-x-4 gap-y-1">
        <dt className="text-muted-foreground">{t("files.target")}</dt>
        <dd className="font-mono break-all" translate="no">
          {path}
        </dd>
        <dt className="text-muted-foreground">{t("files.replicaLabel")}</dt>
        <dd className="font-mono break-all" translate="no">
          {place.pod}
        </dd>
      </dl>
    </Confirm>
  )
}

/** One file, as raw bytes. */
const send = (
  place: Place,
  path: string,
  file: File,
  replace: boolean,
  onProgress: (done: number) => void,
) =>
  putBytes(
    zeabur.getUploadFileUrl(place.project, place.pod, {
      ...reader(place),
      path,
      ...(replace ? { replace } : {}),
    }),
    file,
    onProgress,
  )

function PodUploadDialog({
  place,
  files,
  folder,
  chosen,
  onClose,
  onProgress,
}: {
  place: Place
  files: Files
  folder: string
  chosen: File[]
  onClose: () => void
  onProgress: (uploads: Upload[]) => void
}) {
  const t = useT()
  const size = useSize()
  const listed = useQuery(listQuery(place, folder, "")).data?.items ?? []
  const existing = new Set(listed.map((e) => e.name))
  const tooLarge = chosen.some((f) => f.size > files.limits.transfer)
  return (
    <UploadDialog
      chosen={chosen}
      existing={existing}
      where={
        <p>
          {t("files.uploadTo")}{" "}
          <span className="font-mono" translate="no">
            {folder}
          </span>
        </p>
      }
      blocked={tooLarge}
      send={(file, progress) =>
        send(place, join(folder, file.name), file, existing.has(file.name), progress)
      }
      refresh={() => refreshFiles(place.project, place.pod)}
      onClose={onClose}
      onProgress={onProgress}
    >
      {tooLarge ? (
        <Alert variant="destructive" role="note">
          <WarningFillIcon aria-hidden="true" />
          <AlertDescription>
            {t("files.uploadTooLarge", size(files.limits.transfer))}
          </AlertDescription>
        </Alert>
      ) : (
        <p className="type-meta text-muted-foreground">
          {t("files.uploadLimit", size(files.limits.transfer))}
        </p>
      )}
      <LostWarning mount={mountOf(files.mounts, folder)} />
    </UploadDialog>
  )
}
