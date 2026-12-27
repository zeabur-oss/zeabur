import { useQuery } from "@tanstack/react-query"
import { useEffect, useRef, useState, type ReactNode } from "react"
import DatabaseIcon from "~icons/ph/database"
import HardDrivesIcon from "~icons/ph/hard-drives"
import StackIcon from "~icons/ph/stack"
import TerminalWindowIcon from "~icons/ph/terminal-window"

import { unreadWhy, isUnread, type Schemas } from "@/api/client"
import { databasesQuery, nodesQuery, projectQuery, toolsQuery } from "@/api/queries"
import { ConnectRow, RowText } from "@/components/dock/row"
import { ToolsPods } from "@/components/dock/tabs"
import { EmptyPage } from "@/components/empty-page"
import { GateNote, useClusterAdmin, useGate } from "@/components/gate"
import { toolsNotice } from "@/model/terminal"
import { clusterToolsQuery } from "@/api/cluster-tools"
import { useOpenTerminal, useOwnTerminal } from "@/components/open-terminal"
import { LoadingRows } from "@/components/page"
import { Problem } from "@/components/problem"
import { refusedAmong, UnreadKinds } from "@/components/refused"
import { nodeReady, serverState } from "@/components/server-state"
import { ServiceIcon } from "@/components/service-icon"
import { plainReason, StatusDot } from "@/components/status"
import { useI18n, useT } from "@/i18n"
import { openDatabaseShell, openKubectl, openShell } from "@/lib/dock"
import { formatAgo } from "@/lib/format"
import { usePlace } from "@/lib/place"
import { podRuns, shortPodName, type Pod } from "@/model/service"
import { firstPlace, terminalPlaces, type TerminalPlace } from "@/model/terminal-places"

const KUBECTL = "kubectl"
const SERVERS = "servers"

/** What a terminal can open in: a service of the project on screen, then one of its replicas; for a
 * cluster administrator, a server too. */
export function TerminalPicker({ autoFocus = false }: { autoFocus?: boolean }) {
  const t = useT()
  const { project } = usePlace()
  const admin = useClusterAdmin()
  const root = useRef<HTMLDivElement>(null)
  useEffect(() => {
    if (autoFocus) root.current?.focus()
  }, [autoFocus])
  return (
    <div
      ref={root}
      role="group"
      tabIndex={-1}
      aria-label={t("dock.new")}
      className="@container flex min-h-0 flex-1 outline-none"
    >
      {project ? (
        <ProjectPicker key={project} project={project} servers={admin} />
      ) : admin ? (
        <>
          <PlaceList>
            <ServersItem current />
          </PlaceList>
          <PlacePanel>
            <Servers />
          </PlacePanel>
        </>
      ) : (
        <EmptyPage
          icon={TerminalWindowIcon}
          title={t("dock.emptyTitle")}
          text={t("dock.emptyBody")}
          framed
        />
      )}
    </div>
  )
}

function useTools(project: string) {
  const { data, error } = useQuery({
    ...toolsQuery(project),
    refetchInterval: (query) => {
      const pods = query.state.data?.pods ?? []
      return pods.some((p) => !p.ready) ? 1500 : pods.length > 0 ? 15_000 : false
    },
  })
  return {
    tools: !error && data?.available ? data : undefined,
    notice: toolsNotice(data, error),
  } as const
}

type Choice =
  | { kind: "place"; place: TerminalPlace }
  | { kind: "kubectl" }
  | { kind: "servers" }
  | undefined

/** What is chosen: what the person clicked, until they move to another service; before that, the
 * service on screen. */
function useChoice(places: TerminalPlace[], kubectl: boolean, servers: boolean) {
  const here = usePlace()
  const page = `${here.service} ${here.database}`
  const [clicked, setClicked] = useState({ page, id: "" })
  const id = clicked.page === page ? clicked.id : undefined
  const place = places.find((p) => p.id === id) ?? firstPlace(places, here)
  const choice = chosen(place, id, kubectl, servers)
  return { choice, choose: (next: string) => setClicked({ page, id: next }) }
}

function chosen(
  place: TerminalPlace | undefined,
  id: string | undefined,
  kubectl: boolean,
  servers: boolean,
): Choice {
  if (servers && (id === SERVERS || (!place && !kubectl))) return { kind: "servers" }
  if (kubectl && (id === KUBECTL || !place)) return { kind: "kubectl" }
  return place && { kind: "place", place }
}

function ProjectPicker({ project, servers }: { project: string; servers: boolean }) {
  const t = useT()
  const view = useQuery(projectQuery(project))
  const databases = useQuery(databasesQuery(project))
  const { tools, notice } = useTools(project)
  const places = terminalPlaces(view.data, databases.data?.items ?? [])
  const { choice, choose } = useChoice(places, !!tools, servers)
  if (view.isPending)
    return (
      <div className="flex-1 p-4">
        <LoadingRows label={t("common.loading")} rows={3} />
      </div>
    )
  return (
    <>
      {choice ? (
        <Places
          places={places}
          kubectl={!!tools}
          servers={servers}
          choice={choice}
          onChoose={choose}
        />
      ) : null}
      <PlacePanel>
        {notice && choice?.kind !== "servers" ? (
          <p className="text-sm text-secondary">{t(notice)}</p>
        ) : null}
        {[view, databases]
          .map(unreadWhy)
          .map((error, i) => (error ? <Problem key={i} error={error} /> : null))}
        {choice || view.data ? (
          <Chosen
            project={project}
            choice={choice}
            tools={tools?.pods}
            errors={view.data?.errors}
          />
        ) : null}
      </PlacePanel>
    </>
  )
}

type ToolsPod = { name: string; ready: boolean; stopsAt?: string | null }

function Chosen({
  project,
  choice,
  tools = [],
  errors = [],
}: {
  project: string
  choice: Choice
  tools?: ToolsPod[]
  errors?: Schemas.Status[]
}) {
  const t = useT()
  if (!choice) return <EmptyPage icon={StackIcon} title={t("project.noServices")} framed />
  if (choice.kind === "servers") return <Servers />
  if (choice.kind === "kubectl") return <Kubectl project={project} pods={tools} />
  const refused = refusedAmong(errors, ["pods"])
  if (!choice.place.pods.length && refused.length) return <UnreadKinds errors={refused} />
  return <Replicas project={project} place={choice.place} />
}

function Places({
  places,
  kubectl,
  servers,
  choice,
  onChoose,
}: {
  places: TerminalPlace[]
  /** The project offers a kubectl terminal. */
  kubectl: boolean
  servers: boolean
  choice: NonNullable<Choice>
  onChoose: (id: string) => void
}) {
  const current = choice.kind === "place" ? choice.place.id : choice.kind
  return (
    <PlaceList>
      {places.map((place) => (
        <PlaceItem
          key={place.id}
          place={place}
          current={place.id === current}
          onChoose={() => onChoose(place.id)}
        />
      ))}
      {kubectl || servers ? (
        <div className="flex flex-col gap-0.5 border-main not-first:mt-1.5 not-first:border-t not-first:pt-2">
          {servers ? (
            <ServersItem current={current === SERVERS} onChoose={() => onChoose(SERVERS)} />
          ) : null}
          {kubectl ? (
            <Item
              icon={
                <TerminalWindowIcon aria-hidden="true" className="size-4 shrink-0 text-secondary" />
              }
              current={current === KUBECTL}
              onChoose={() => onChoose(KUBECTL)}
            >
              {KUBECTL}
            </Item>
          ) : null}
        </div>
      ) : null}
    </PlaceList>
  )
}

function PlaceList({ children }: { children: ReactNode }) {
  const t = useT()
  return (
    <nav
      aria-label={t("dock.places")}
      className="flex w-36 shrink-0 flex-col gap-0.5 overflow-y-auto border-r border-main p-2 @xl:w-60"
    >
      {children}
    </nav>
  )
}

const PlacePanel = ({ children }: { children: ReactNode }) => (
  <div className="flex min-w-0 flex-1 flex-col gap-2 overflow-y-auto p-2">{children}</div>
)

function ServersItem({ current, onChoose }: { current: boolean; onChoose?: () => void }) {
  return (
    <Item
      icon={<HardDrivesIcon aria-hidden="true" className="size-4 shrink-0 text-secondary" />}
      current={current}
      onChoose={onChoose}
    >
      {useT()("cluster.nodes")}
    </Item>
  )
}

/** A root shell needs the server to answer. */
function Servers() {
  const t = useT()
  const nodes = useQuery(nodesQuery)
  const open = useOpenTerminal()
  const local = useOwnTerminal()
  const tools = useQuery({ ...clusterToolsQuery, enabled: !local })
  const notice = toolsNotice(tools.data, tools.error)
  if (!local && notice) return <p className="text-sm text-secondary">{t(notice)}</p>
  if (nodes.isPending) return <LoadingRows label={t("common.loading")} rows={3} />
  if (isUnread(nodes)) return <Problem error={nodes.error} />
  return (
    <ul className="flex flex-col gap-0.5">
      {nodes.data.items.map((node) => {
        const { health, words } = serverState(t, node)
        return (
          <li key={node.name}>
            <ConnectRow
              onConnect={
                nodeReady(node) && (local || tools.data?.available)
                  ? () => open.server(node.name)
                  : undefined
              }
            >
              <StatusDot health={health} />
              <RowText name={<span translate="no">{node.name}</span>}>
                <span className={health === "ok" ? "sr-only" : "text-main"}>{words}</span>
                {node.internalIp ? <span translate="no">{node.internalIp}</span> : null}
              </RowText>
            </ConnectRow>
          </li>
        )
      })}
    </ul>
  )
}

function Item({
  icon,
  current,
  trailing,
  onChoose,
  children,
}: {
  icon: ReactNode
  current: boolean
  trailing?: ReactNode
  onChoose?: () => void
  children: ReactNode
}) {
  const button = useRef<HTMLButtonElement>(null)
  useEffect(() => {
    if (current) button.current?.scrollIntoView({ block: "nearest" })
  }, [current])
  return (
    <button
      ref={button}
      type="button"
      aria-current={current ? "true" : undefined}
      onClick={onChoose}
      className="flex min-h-9 w-full shrink-0 items-center gap-2.5 rounded-md px-2.5 py-1.5 text-left text-sm text-main transition-colors hover:bg-v2-surface-hover aria-current:bg-v2-surface-active aria-current:font-medium"
    >
      {icon}
      <span className="min-w-0 flex-1 truncate" translate="no">
        {children}
      </span>
      {trailing}
    </button>
  )
}

function PlaceItem({
  place,
  current,
  onChoose,
}: {
  place: TerminalPlace
  current: boolean
  onChoose: () => void
}) {
  const t = useT()
  const trouble = place.health === "fail" || place.health === "warn"
  return (
    <Item
      icon={
        place.service ? (
          <ServiceIcon service={place.service} />
        ) : (
          <DatabaseIcon aria-hidden="true" className="size-4 shrink-0 text-muted-foreground" />
        )
      }
      current={current}
      trailing={
        trouble ? (
          <>
            <StatusDot health={place.health} />
            <span className="sr-only">
              {t(place.health === "fail" ? "status.failed" : "status.degraded")}
            </span>
          </>
        ) : null
      }
      onChoose={onChoose}
    >
      {place.title}
    </Item>
  )
}

function Replicas({ project, place }: { project: string; place: TerminalPlace }) {
  const t = useT()
  const gate = useGate(project, "openTerminal")
  const connect = (pod: string) =>
    place.service
      ? openShell(project, place.service, pod)
      : openDatabaseShell(project, place.database, pod)
  if (place.pods.length === 0)
    return <p className="px-2.5 py-2 type-body text-secondary">{t("pod.none")}</p>
  return (
    <>
      {gate.open ? null : (
        <div className="px-2.5 py-1.5">
          <GateNote gate={gate} />
        </div>
      )}
      <ul className="flex flex-col gap-0.5">
        {place.pods.map((pod) => (
          <li key={pod.name}>
            <ConnectRow onConnect={gate.open && podRuns(pod) ? () => connect(pod.name) : undefined}>
              <Replica
                pod={pod}
                name={shortPodName(place.service ?? place.database, pod)}
                primary={place.database?.primary === pod.name}
              />
            </ConnectRow>
          </li>
        ))}
      </ul>
    </>
  )
}

function Replica({ pod, name, primary }: { pod: Pod; name: string; primary: boolean }) {
  const t = useT()
  const { locale } = useI18n()
  const word =
    plainReason(t, pod.cause) ??
    t(pod.ready ? "pod.ready" : podRuns(pod) ? "pod.notReady" : "dock.notRunning")
  return (
    <>
      <StatusDot health={pod.health} />
      <RowText
        name={
          <span translate="no" title={pod.name}>
            {name}
          </span>
        }
      >
        <span className={pod.health === "ok" ? "sr-only" : "text-main"}>{word}</span>
        {primary ? <span>{t("pod.primary")}</span> : null}
        {pod.node ? <span translate="no">{pod.node}</span> : null}
        {pod.createdAt ? (
          <span>{t("overview.started", formatAgo(pod.createdAt, locale))}</span>
        ) : null}
      </RowText>
    </>
  )
}

function Kubectl({ project, pods }: { project: string; pods: ToolsPod[] }) {
  const t = useT()
  return (
    <>
      {pods.some((pod) => pod.ready) ? null : (
        <ConnectRow onConnect={() => openKubectl(project)}>
          <RowText name={t("dock.inProject", project)} />
        </ConnectRow>
      )}
      {pods.length > 0 ? <ToolsPods project={project} pods={pods} /> : null}
    </>
  )
}
