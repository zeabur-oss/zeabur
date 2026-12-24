import { useQuery } from "@tanstack/react-query"
import { useMemo, useState, type ReactNode } from "react"

import { toProblem } from "@/api/client"
import { filesQuery, type Place as Reader } from "@/api/files"
import { FilesFrame, toolbarRow } from "@/components/files/frame"
import { FileManager } from "@/components/files/manager"
import { PlacesMenu, Sidebar } from "@/components/files/sidebar"
import type { At, FileSource, Place } from "@/components/files/source"
import { useGateReason, useHereGate } from "@/components/gate"
import { LoadingRows } from "@/components/page"
import { Problem } from "@/components/problem"
import { isRefusal } from "@/components/refused"
import { useT, type Translate } from "@/i18n"
import { nameOf, parentOf } from "@/lib/paths"
import { podRuns, shortPodName, type Pod } from "@/model/service"
import { ContainerFiles, SourceEditor } from "@/routes/service/container-document"
import { containerSource } from "@/routes/service/container-source"
import {
  markOf,
  outOfReach,
  sourceOf,
  startFolder,
  type Files,
  type Mount,
  type Source,
} from "@/routes/service/file-paths"
import { DebugOffer, RefusedFiles, Unread } from "@/routes/service/file-states"
import { ReplicaPicker } from "@/routes/service/replica-picker"
import { Button } from "@zeabur-oss/design-system/components/button"

/** All four are given, so going elsewhere clears the ones left out. */
export type FilePlace = Record<"pod" | "container" | "path" | "file", string | undefined>

interface PodFilesProps {
  project: string
  /** The kind of the object the replicas belong to. */
  kind: string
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
  const { project, kind, containersOf, at, onGo } = props
  const t = useT()
  const pods = [...props.pods.filter(podRuns), ...props.pods.filter((p) => !podRuns(p))]
  const pod = pods.find((p) => p.name === at.pod) ?? pods[0]
  const containers = pod ? containersOf(pod) : []
  const container = containers.find((c) => c === at.container) ?? containers[0]
  if (!pod || !container)
    return (
      <FilesFrame>
        <Unread
          title={t("files.notRunningTitle")}
          body={t("files.notRunningBody")}
          mounts={[]}
          onEdit={() => undefined}
        />
      </FilesFrame>
    )
  const running = pods.find((p) => podRuns(p) && p.name !== pod.name)
  const short = (p: Pod) => shortPodName({ kind }, p)
  return (
    <Container
      key={`${pod.name}/${container}`}
      {...props}
      project={project}
      pod={pod.name}
      container={container}
      stopped={
        containers.length > 1
          ? t("files.stoppedContainer", container)
          : pods.length > 1
            ? t("files.stoppedTitle", short(pod))
            : t("files.stoppedOnly")
      }
      running={
        running && {
          name: short(running),
          open: () => onGo({ ...at, pod: running.name }),
        }
      }
      picker={
        pods.length > 1 || containers.length > 1 ? (
          <ReplicaPicker
            kind={kind}
            pods={pods}
            pod={pod}
            containers={containers}
            container={container}
            onPod={(name) => onGo({ ...at, pod: name })}
            onContainer={(name) =>
              onGo({ pod: pod.name, container: name, path: undefined, file: undefined })
            }
          />
        ) : undefined
      }
    />
  )
}

/** The mounts, the program's folder and all files. */
function placesOf(
  t: Translate,
  files: Files,
  current: string,
  onOpen: (path: string, mount?: Mount) => void,
): Place[] {
  const mounts = files.mounts.filter((m) => m.path !== "/")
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

function Container({
  project,
  pod,
  container,
  database = false,
  at,
  stopped,
  running,
  picker,
  onTerminal,
  onGo,
}: PodFilesProps & {
  pod: string
  container: string
  /** The sentence for a replica or container that does not run. */
  stopped: string
  running?: { name: string; open: () => void }
  picker?: ReactNode
}) {
  const t = useT()
  const [waiting, setWaiting] = useState(false)
  // Kept here, so the editor stays open when the replica starts or stops meanwhile.
  const [editor, setEditor] = useState<Source>()
  const why = useGateReason()(useHereGate("openTerminal"))
  const { data, isPending, error } = useQuery({
    ...filesQuery(project, pod, container),
    // A stopped container is read again until it runs; a starting debug container until it reads.
    refetchInterval: (q) => {
      const kind = q.state.data?.reader.kind
      if (kind === "notRunning") return 3000
      return waiting && kind === "none" ? 1500 : false
    },
  })
  const reader: Reader = { project, pod, container, via: data?.reader.via ?? undefined }
  const folder = at.path ?? (data ? startFolder(data, database) : "/")
  const go = ({ folder: path, file }: At) => onGo({ ...at, path, file })
  const places = data
    ? placesOf(t, data, at.file ? `${folder}/${at.file}` : folder, (path, mount) =>
        go(mount?.file ? { folder: parentOf(path), file: nameOf(path) } : { folder: path }),
      )
    : []
  const editable = places.flatMap((place): Place[] => {
    const source = sourceOf(data?.mounts.find((m) => m.path === place.key))
    return source
      ? [{ ...place, folder: undefined, current: false, onOpen: () => setEditor(source) }]
      : []
  })
  const framed = (children: ReactNode, shown: Place[] = []) => (
    <div className="@container">
      <FilesFrame
        toolbar={
          picker || shown.length > 1 ? (
            <div className={`${toolbarRow} @2xl:hidden`}>
              {picker}
              <PlacesMenu title={t("files.places")} places={shown} named={!picker} />
            </div>
          ) : undefined
        }
        sidebar={
          picker || shown.length > 0 ? (
            <Sidebar picker={picker} title={t("files.places")} places={shown} />
          ) : undefined
        }
      >
        <div className="min-h-0 flex-1">{children}</div>
      </FilesFrame>
      <SourceEditor project={project} source={editor} onClose={() => setEditor(undefined)} />
    </div>
  )
  const refused = (problem: unknown) =>
    isRefusal(toProblem(problem)) ? (
      <RefusedFiles project={project} problem={toProblem(problem)} />
    ) : (
      <Problem error={problem} />
    )
  if (!data)
    return framed(
      <div className="p-4">
        {isPending ? <LoadingRows label={t("files.loading")} /> : refused(error)}
      </div>,
    )
  if (data.reader.kind === "notRunning")
    return framed(
      <Unread
        title={data.reader.reason ? t("files.stoppedWhy", stopped, data.reader.reason) : stopped}
        body={t(editable.length > 0 ? "files.stoppedSources" : "files.stoppedBody")}
        mounts={data.mounts}
        running={running}
        onEdit={setEditor}
      />,
      editable,
    )
  if (data.reader.kind === "none")
    return framed(
      <Unread
        title={t("files.noToolsTitle")}
        body={t("files.noToolsBody")}
        mounts={data.mounts}
        onEdit={setEditor}
      >
        <DebugOffer
          place={reader}
          files={data}
          waiting={waiting}
          onWaiting={() => setWaiting(true)}
        />
      </Unread>,
      editable,
    )
  if (outOfReach(data, at.file ? `${folder}/${at.file}` : folder))
    return framed(
      <Unread
        title={t("files.outOfReach")}
        body={t("files.viaDebug", reader.via ?? "")}
        mounts={[]}
        onEdit={setEditor}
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
      </Unread>,
      places,
    )
  return (
    <Reachable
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
}

function Reachable({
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
  reader: Reader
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
  const source: FileSource = containerSource(t, reader, files, {
    why,
    database,
    openTerminal: onTerminal && ((folder) => onTerminal({ pod, container }, folder)),
  })
  const open = useMemo(() => ({ project, mounts: files.mounts }), [project, files.mounts])
  return (
    <ContainerFiles value={open}>
      {reader.via ? (
        <p className="px-1 pb-3 type-meta text-secondary">{t("files.viaDebug", reader.via)}</p>
      ) : null}
      <FileManager
        source={source}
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
