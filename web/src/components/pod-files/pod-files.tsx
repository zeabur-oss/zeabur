import { useQuery } from "@tanstack/react-query"
import { useMemo, useState, type ReactNode } from "react"

import { toProblem } from "@/api/client"
import { filesQuery, type ContainerPlace } from "@/api/files"
import { FilesFrame, toolbarRow } from "@/components/files/frame"
import { FileManager } from "@/components/files/manager"
import { PlacesMenu, Sidebar } from "@/components/files/sidebar"
import type { At, FileSource, Place } from "@/components/files/source"
import { useGateReason, useHereGate } from "@/components/gate"
import { LoadingRows } from "@/components/page"
import { Problem } from "@/components/problem"
import { isRefusal } from "@/components/refused"
import { useT, type Translate } from "@/i18n"
import { join, nameOf, parentOf } from "@/api/paths"
import { named } from "@/lib/named"
import { useKeeping, type Keeping } from "@/components/pod-files/kept-file"
import { podRuns, type Pod, type Service } from "@/model/service"
import { ContainerFiles, SourceEditor } from "@/components/pod-files/container-document"
import { containerSource } from "@/components/pod-files/container-source"
import {
  canKeep,
  mountOf,
  markOf,
  outOfReach,
  sourceOf,
  startFolder,
  type Files,
  type Mount,
  type Source,
} from "@/components/pod-files/file-paths"
import { DebugOffer, RefusedFiles, Unread } from "@/components/pod-files/file-states"
import { ReplicaPicker } from "@/components/pod-files/replica-picker"
import { Button } from "@zeabur-oss/design-system/components/button"

/** All four are given, so going elsewhere clears the ones left out. */
export type FilePlace = Record<"pod" | "container" | "path" | "file", string | undefined>

interface PodFilesProps {
  service?: Service
  project: string
  /** The short name of a replica. */
  nameOf: (pod: Pod) => string
  pods: Pod[]
  /** The containers whose files are offered. */
  containersOf: (pod: Pod) => string[]
  /** Their disks hold a database's own files. */
  database?: boolean
  /** Opens a terminal in a folder of the container. */
  onTerminal?: (place: { pod: string; container: string }, folder: string) => void
  at: FilePlace
  onGo: (place: FilePlace) => void
}

/** The files in the replicas of a service or a database, as its program sees them. */
export function PodFiles(props: PodFilesProps) {
  const { project, nameOf: short, containersOf, at, onGo } = props
  const t = useT()
  const pods = [...props.pods.filter(podRuns), ...props.pods.filter((p) => !podRuns(p))]
  const pod = named(pods, at.pod, (p) => p.name)
  const containers = pod
    ? containersOf(pod)
    : (props.service?.containers.filter((c) => !c.init).map((c) => c.name) ?? [])
  const container = named(containers, at.container, (c) => c)
  const keeping = useKeeping(project, props.service, container)
  const picker =
    pods.length > 1 || containers.length > 1 || (pods.length > 0 && (!pod || !container)) ? (
      <ReplicaPicker
        nameOf={short}
        pods={pods}
        pod={pod}
        containers={containers}
        container={container}
        onPod={(name) => onGo({ ...at, pod: name })}
        onContainer={(name) =>
          onGo({ pod: pod?.name, container: name, path: undefined, file: undefined })
        }
      />
    ) : undefined
  if (!pod || !container)
    return (
      <>
        <NoFiles
          missing={missingOf(pods, pod, containers)}
          picker={picker}
          keeping={keeping}
          managed={props.service?.provenance.tool ?? undefined}
        />
        {keeping?.dialogs}
      </>
    )
  const running = pods.find((p) => podRuns(p) && p.name !== pod.name)
  return (
    <>
      <Container
        keeping={keeping}
        key={`${pod.name}/${container}`}
        {...props}
        project={project}
        pod={pod.name}
        container={container}
        stopped={stoppedText(t, pods, short(pod), containers, container)}
        running={
          running && {
            name: short(running),
            open: () => onGo({ ...at, pod: running.name }),
          }
        }
        picker={picker}
      />
      {keeping?.dialogs}
    </>
  )
}

type Missing = "notRunning" | "replica" | "container"

function missingOf(pods: Pod[], pod: Pod | undefined, containers: string[]): Missing {
  if (pods.length === 0) return "notRunning"
  if (!pod) return "replica"
  return containers.length === 0 ? "notRunning" : "container"
}

const missingWords = {
  notRunning: ["files.notRunningTitle", "files.notRunningBody"],
  replica: ["files.gone", "files.goneBody"],
  container: ["files.goneContainer", "files.goneContainerBody"],
} as const

function offlineBody(t: Translate, managed?: string, keeping?: Keeping) {
  if (managed) return t("files.keepManaged", managed)
  if (keeping) return t("files.noReplica")
}

/** No replica runs, or the one in the address is gone and the person chooses again. */
function NoFiles({
  missing,
  picker,
  keeping,
  managed,
}: {
  missing: Missing
  picker: ReactNode
  keeping?: Keeping
  managed?: string
}) {
  const t = useT()
  const [title, body] = missingWords[missing]
  return (
    <FilesFrame>
      <Unread
        title={t(title)}
        body={offlineBody(t, managed, keeping) ?? t(body)}
        mounts={[]}
        onEdit={() => undefined}
      >
        {picker}
        {missing === "notRunning" ? keeping?.offline : null}
      </Unread>
    </FilesFrame>
  )
}

function stoppedText(
  t: Translate,
  pods: Pod[],
  pod: string,
  containers: string[],
  container: string,
): string {
  if (containers.length > 1) return t("files.stoppedContainer", container)
  return pods.length > 1 ? t("files.stoppedTitle", pod) : t("files.stoppedOnly")
}

/** The mounts, the program's folder and all files. */
function placesOf(
  t: Translate,
  files: Files,
  current: string,
  onOpen: (path: string, mount?: Mount) => void,
): Place[] {
  const mounts = files.mounts.filter((m) => m.path !== "/" && !outOfReach(files, m.path))
  const inside = files.reader.kind === "container"
  const program = inside ? files.workingDir : undefined
  const place = (path: string, mark: Place["mark"], mount?: Mount): Place => ({
    key: path,
    name: path === "/" ? "/" : nameOf(path),
    mark,
    note: t(`files.mark.${mark}`),
    folder: inside && !mount?.file ? path : undefined,
    current: current === path,
    onOpen: () => onOpen(path, mount),
  })
  return [
    ...(program && program !== "/" && !mounts.some((m) => m.path === program)
      ? [place(program, "program")]
      : []),
    ...mounts.map((m) => place(m.path, markOf(m) ?? "volume", m)),
    ...(inside ? [place("/", "all")] : []),
  ]
}

/** The files' reader and mounts, read again while the reader is on its way. */
function useFiles(project: string, pod: string, container: string) {
  const [waiting, setWaiting] = useState(false)
  const query = useQuery({
    ...filesQuery(project, pod, container),
    // A stopped container is read again until it runs; a starting debug container until it reads.
    refetchInterval: (q) => {
      const kind = q.state.data?.reader.kind
      if (kind === "notRunning") return 3000
      return waiting && kind === "none" ? 1500 : false
    },
  })
  return { ...query, waiting, wait: () => setWaiting(true) }
}

/** The card without a file manager: why there is none, and the places that open all the same. */
function Framed({
  picker,
  places,
  children,
}: {
  picker?: ReactNode
  places: Place[]
  children: ReactNode
}) {
  const t = useT()
  const title = t("files.places")
  return (
    <div className="@container">
      <FilesFrame
        toolbar={
          picker || places.length > 1 ? (
            <div className={`${toolbarRow} @2xl:hidden`}>
              {picker}
              <PlacesMenu title={title} places={places} named={!picker} />
            </div>
          ) : undefined
        }
        sidebar={
          picker || places.length > 0 ? (
            <Sidebar picker={picker} title={title} places={places} />
          ) : undefined
        }
      >
        <div className="min-h-0 flex-1">{children}</div>
      </FilesFrame>
    </div>
  )
}

function useSourceEditor(project: string, keeping?: Keeping) {
  const [editor, setEditor] = useState<Source>()
  const edit = (source: Source) => {
    const kept = keeping?.files.find(
      (m) => m.object?.name === source.name && m.kind === source.kind,
    )
    if (kept) keeping?.replace(kept.mountPath, source.kind === "Secret")
    else setEditor(source)
  }
  return {
    edit,
    editor: <SourceEditor project={project} source={editor} onClose={() => setEditor(undefined)} />,
  }
}

function locationOf(
  t: Translate,
  data: Files,
  database: boolean,
  at: FilePlace,
  onGo: PodFilesProps["onGo"],
) {
  const folder = at.path ?? startFolder(data, database)
  const path = at.file ? join(folder, at.file) : folder
  const go = ({ folder: next, file }: At) => onGo({ ...at, path: next, file })
  const places = placesOf(t, data, path, (next, mount) =>
    go(mount?.file ? { folder: parentOf(next), file: nameOf(next) } : { folder: next }),
  )
  return { folder, path, go, places }
}

function Container(
  props: PodFilesProps & {
    keeping?: Keeping
    pod: string
    container: string
    /** The sentence for a replica or container that does not run. */
    stopped: string
    running?: { name: string; open: () => void }
    picker?: ReactNode
  },
) {
  const { project, pod, container, database = false, at, picker, onTerminal, onGo } = props
  const t = useT()
  // Kept here, so the editor stays open when the replica starts or stops meanwhile.
  const { edit, editor } = useSourceEditor(project, props.keeping)
  const why = useGateReason()(useHereGate("openTerminal"))
  const { data, isPending, error, waiting, wait } = useFiles(project, pod, container)
  const refused = (problem: unknown) =>
    isRefusal(toProblem(problem)) ? (
      <RefusedFiles project={project} problem={toProblem(problem)} />
    ) : (
      <Problem error={problem} />
    )
  if (!data)
    return (
      <Framed picker={picker} places={[]}>
        <div className="p-4">
          {isPending ? <LoadingRows label={t("files.loading")} /> : refused(error)}
        </div>
      </Framed>
    )
  const reader: ContainerPlace = { project, pod, container, via: data.reader.via ?? undefined }
  const managed = props.service?.provenance.tool ?? undefined
  const { folder, path, go, places } = locationOf(t, data, database, at, onGo)
  if (reads(data) && !outOfReach(data, path))
    return (
      <Reachable
        keeping={props.keeping}
        managed={managed}
        reader={reader}
        files={data}
        why={why}
        database={database}
        at={{ folder, file: at.file }}
        places={places}
        picker={picker}
        onTerminal={onTerminal}
        renderProblem={refused}
        onGo={go}
      />
    )
  return (
    <>
      <Framed picker={picker} places={reads(data) ? places : editable(data, places, edit)}>
        <Unreachable
          files={data}
          reader={reader}
          places={places}
          keeping={props.keeping}
          managed={managed}
          stopped={props.stopped}
          running={props.running}
          onEdit={edit}
        >
          <DebugOffer place={reader} files={data} waiting={waiting} onWaiting={wait} />
        </Unreachable>
      </Framed>
      {editor}
    </>
  )
}

const reads = ({ reader: { kind } }: Files) => kind !== "notRunning" && kind !== "none"

/** The places made of a ConfigMap or Secret, which opens without the container. */
const editable = (files: Files, places: Place[], onEdit: (source: Source) => void) =>
  places.flatMap((place): Place[] => {
    const source = sourceOf(files.mounts.find((m) => m.path === place.key))
    return source
      ? [{ ...place, folder: undefined, current: false, onOpen: () => onEdit(source) }]
      : []
  })

/** Why the folder cannot be read, and what helps. */
function Unreachable({
  keeping,
  managed,
  files: { reader: by, mounts },
  reader,
  places,
  stopped,
  running,
  children,
  onEdit,
}: {
  keeping?: Keeping
  managed?: string
  files: Files
  reader: ContainerPlace
  places: Place[]
  stopped: string
  running?: { name: string; open: () => void }
  /** Offered when the image has no `tar`. */
  children: ReactNode
  onEdit: (source: Source) => void
}) {
  const t = useT()
  if (by.kind === "notRunning")
    return (
      <Unread
        title={by.reason ? t("files.stoppedWhy", stopped, by.reason) : stopped}
        body={
          offlineBody(t, managed, keeping) ??
          t(mounts.some(sourceOf) ? "files.stoppedSources" : "files.stoppedBody")
        }
        mounts={mounts.filter((m) => !keeping?.files.some((f) => f.mountPath === m.path))}
        running={running}
        onEdit={onEdit}
      >
        {keeping?.offline}
      </Unread>
    )
  if (by.kind === "none")
    return (
      <Unread
        title={t("files.noToolsTitle")}
        body={t("files.noToolsBody")}
        mounts={mounts}
        onEdit={onEdit}
      >
        {children}
      </Unread>
    )
  return (
    <Unread
      title={t("files.outOfReach")}
      body={t("files.viaDebug", reader.via ?? "")}
      mounts={[]}
      onEdit={onEdit}
    >
      <ul className="flex flex-col items-center gap-1">
        {places.map((place) => (
          <li key={place.key}>
            <Button variant="ghost" size="sm" onClick={place.onOpen}>
              {place.key}
            </Button>
          </li>
        ))}
      </ul>
    </Unread>
  )
}

function withKeeping(
  source: FileSource,
  mounts: Mount[],
  folder: string,
  t: Translate,
  managed?: string,
  keeping?: Keeping,
): FileSource {
  if (managed)
    return {
      ...source,
      note: (path) =>
        canKeep(mountOf(mounts, path)) ? t("files.keepManaged", managed) : source.note(path),
    }
  if (!keeping) return { ...source }
  return {
    ...source,
    stopKeeping: keeping.stop,
    newFile: canKeep(mountOf(mounts, folder)) ? (path) => keeping.add(path, source) : undefined,
  }
}

function Reachable({
  keeping,
  managed,
  reader,
  files,
  why,
  database,
  at,
  places,
  picker,
  onTerminal,
  renderProblem,
  onGo,
}: {
  keeping?: Keeping
  managed?: string
  reader: ContainerPlace
  files: Files
  why?: string
  database: boolean
  at: At
  places: Place[]
  picker?: ReactNode
  onTerminal: PodFilesProps["onTerminal"]
  renderProblem: (error: unknown) => ReactNode
  onGo: (at: At) => void
}) {
  const t = useT()
  const { pod, container, project } = reader
  const source = containerSource(t, reader, files, {
    why,
    database,
    openTerminal: onTerminal && ((folder) => onTerminal({ pod, container }, folder)),
  })
  const open = useMemo(
    () => ({ project, mounts: files.mounts, keeping }),
    [project, files.mounts, keeping],
  )
  return (
    <ContainerFiles value={open}>
      {keeping?.files
        .filter(
          (m) => !files.mounts.some((p) => p.path === m.mountPath && p.object === m.object?.name),
        )
        .map((m) => (
          <div key={m.mountPath} className="flex flex-wrap items-center gap-2 pb-2 text-sm">
            <span className="wrap-anywhere">{t("files.notHere", m.mountPath)}</span>
            <Button variant="outline" size="sm" onClick={keeping.stop(m.mountPath)?.run}>
              {keeping.stop(m.mountPath)?.label}
            </Button>
          </div>
        ))}
      {reader.via ? (
        <p className="px-1 pb-3 type-meta text-secondary">{t("files.viaDebug", reader.via)}</p>
      ) : null}
      <FileManager
        source={withKeeping(source, files.mounts, at.folder, t, managed, keeping)}
        at={at}
        places={places}
        placesTitle={t("files.places")}
        picker={picker}
        renderProblem={renderProblem}
        onGo={onGo}
      />
    </ContainerFiles>
  )
}
