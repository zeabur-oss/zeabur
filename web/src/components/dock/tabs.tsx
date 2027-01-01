import { useMutation, useQuery } from "@tanstack/react-query"
import { useEffect, useRef, useState } from "react"
import TerminalWindowIcon from "~icons/ph/terminal-window"

import { isStatus, isUnread } from "@/api/client"
import * as zeabur from "@/api/zeabur"
import {
  applyClusterTools,
  clusterToolsQuery,
  deleteClusterTools,
  refreshClusterTools,
} from "@/api/cluster-tools"
import { databasesQuery } from "@/api/queries/databases"
import { debugQuery, toolsQuery } from "@/api/queries/pods"
import { projectQuery } from "@/api/queries/projects"
import { refresh } from "@/api/query-client"
import { ClusterToolsDialog } from "@/components/cluster-tools"
import { ConnectRow, RowText } from "@/components/dock/row"
import { Session } from "@/components/dock/session"
import { EmptyPage } from "@/components/empty-page"
import { useClusterAdmin } from "@/components/gate"
import { LoadingRows } from "@/components/page"
import { usePlanner } from "@/components/plan/planner"
import { Problem } from "@/components/problem"
import { ToolsOff } from "@/components/tools-off"
import { useI18n, useT } from "@/i18n"
import { clearInput, openClusterKubectl, openKubectl, updateShell, type DockTab } from "@/lib/dock"
import { formatAgo } from "@/lib/format"
import { shortPodName, type Pod } from "@/model/service"
import { terminalUrl, toolsTerminalUrl, toolsLauncher } from "@/model/terminal"
import { Button } from "@zeabur-oss/design-system/components/button"
import { SectionLabel } from "@zeabur-oss/design-system/components/card"
import { Select } from "@zeabur-oss/design-system/components/select"
import { databaseKind } from "@/lib/place"

type ShellTabProps = { tab: Extract<DockTab, { kind: "shell" }>; shown: boolean; focus: number }

/** A shell in one of the service's containers, or a debug container beside it; for a database,
 * its engine's shell in the server's container. */
export function ShellTab(props: ShellTabProps) {
  return props.tab.database ? <DatabaseShell {...props} /> : <ServiceShell {...props} />
}

function ServiceShell({ tab, shown, focus }: ShellTabProps) {
  const t = useT()
  const view = useQuery(projectQuery(tab.project))
  const service = view.data?.services.find(
    (s) => s.kind === tab.service.kind && s.name === tab.service.name,
  )
  if (view.isPending) return <LoadingRows label={t("common.loading")} rows={2} />
  if (isUnread(view)) return <Problem error={view.error} />
  if (!service) return <NoPod gone />
  return (
    <PodShell
      tab={tab}
      shown={shown}
      focus={focus}
      pods={service.pods}
      containers={service.containers.map((c) => c.name)}
      debug
    />
  )
}

function DatabaseShell({ tab, shown, focus }: ShellTabProps) {
  const t = useT()
  const query = useQuery(databasesQuery(tab.project))
  const database = query.data?.items.find(
    (d) => databaseKind(d) === tab.database?.engine && d.name === tab.database.name,
  )
  if (query.isPending) return <LoadingRows label={t("common.loading")} rows={2} />
  if (isUnread(query)) return <Problem error={query.error} />
  if (!database) return <NoPod gone />
  const shell = database.shell ?? undefined
  return (
    <PodShell
      tab={tab}
      shown={shown}
      focus={focus}
      pods={database.pods}
      containers={shell ? [shell.container] : []}
      preferred={shell}
    />
  )
}

function NoPod({ gone = false }: { gone?: boolean }) {
  const t = useT()
  return (
    <EmptyPage
      icon={TerminalWindowIcon}
      title={t(gone ? "dock.gone" : "logs.noPods")}
      text={gone ? undefined : t("terminal.noPodsBody")}
      framed
    />
  )
}

function PodShell({
  tab,
  shown,
  focus,
  pods,
  containers,
  preferred,
  debug: offersDebug = false,
}: ShellTabProps & {
  pods: Pod[]
  /** The containers a pod runs, when the pod does not list them. */
  containers: string[]
  /** Where it opens first, and what runs in that container instead of a shell. */
  preferred?: { pod: string; container: string; command: string[] }
  /** Offers a debug container when the image has no shell. */
  debug?: boolean
}) {
  const t = useT()
  const pod =
    pods.find((p) => p.name === tab.pod) ??
    pods.find((p) => p.name === preferred?.pod) ??
    pods.find((p) => p.ready) ??
    pods[0]
  const containerNames = pod && pod.containers.length > 0 ? pod.containers : containers
  const chosen =
    tab.container && containerNames.includes(tab.container)
      ? tab.container
      : preferred && containerNames.includes(preferred.container)
        ? preferred.container
        : containerNames[0]
  const several = containerNames.length > 1
  const [attempt, setAttempt] = useState(0)
  const [debug, setDebug] = useState<{ pod: string; target?: string; name: string }>()

  // The replica it opened in stays its own, whatever the list says next.
  useEffect(() => {
    if (pod && (tab.pod !== pod.name || (several && tab.container !== chosen)))
      updateShell(tab.id, { pod: pod.name, container: several ? chosen : undefined })
  }, [tab.id, tab.pod, tab.container, pod, chosen, several])

  if (!pod) return <NoPod />
  const debugName = debug?.pod === pod.name && debug.target === chosen ? debug.name : undefined
  const command = preferred && chosen === preferred.container ? preferred.command : []
  const url = terminalUrl(window.location, tab.project, pod.name, debugName ?? chosen, command)
  return (
    <Session
      url={url}
      attempt={attempt}
      project={tab.project}
      shown={shown}
      focus={focus}
      debug={debugName !== undefined}
      input={tab.input}
      onTyped={() => clearInput(tab.id)}
      toolbar={
        <>
          <span
            aria-hidden={pods.length > 1}
            className="px-1 text-xs text-secondary max-sm:sr-only"
          >
            {t("terminal.pod")}
          </span>
          {pods.length > 1 ? (
            <Select
              size="sm"
              value={pod.name}
              onValueChange={(name) => updateShell(tab.id, { pod: name })}
              aria-label={t("terminal.pod")}
              items={pods.map((p) => ({ value: p.name, label: shortPodName(tab.service, p) }))}
            />
          ) : (
            <span className="truncate pr-1 font-mono text-xs" title={pod.name} translate="no">
              {shortPodName(tab.service, pod)}
            </span>
          )}
          {several ? (
            <Select
              size="sm"
              value={chosen}
              onValueChange={(container) => updateShell(tab.id, { container })}
              aria-label={t("logs.container")}
              items={containerNames.map((name) => ({ value: name, label: name }))}
            />
          ) : null}
        </>
      }
      noShell={
        offersDebug ? (
          <DebugOffer
            project={tab.project}
            pod={pod.name}
            container={chosen}
            onAttach={(name) => setDebug({ pod: pod.name, target: chosen, name })}
          />
        ) : undefined
      }
      // Not `a => a + 1`: the refusal's button and the rights it granted both call this, and
      // must start one connection, not two.
      onReconnect={() => setAttempt(attempt + 1)}
    />
  )
}

/** No shell in the image: a debug container brings one. Planned and reviewed as any change; a
 * running one is used again without asking. */
function DebugOffer({
  project,
  pod,
  container,
  onAttach,
}: {
  project: string
  pod: string
  container?: string
  onAttach: (name: string) => void
}) {
  const t = useT()
  const [waiting, setWaiting] = useState(false)
  const status = useQuery({
    ...debugQuery(project, pod, container),
    refetchInterval: (query) => {
      const data = query.state.data
      return waiting && !data?.problem && data?.container?.state !== "running" ? 1500 : false
    },
  })
  const { plan, dialog } = usePlanner(project, () => setWaiting(true), true)
  const current = status.data?.container ?? undefined
  const problem = waiting ? (status.data?.problem ?? undefined) : undefined
  const running = current?.state === "running" ? current.name : undefined
  useEffect(() => {
    if (waiting && running) onAttach(running)
  }, [waiting, running, onAttach])
  const ended = waiting && current?.state === "terminated"
  const start = () => {
    if (running) {
      onAttach(running)
      return
    }
    setWaiting(false)
    plan({
      title: t("action.openDebugTerminal"),
      changes: [{ op: "debugContainer", pod, container }],
      quiet: true,
    })
  }
  return (
    <div className="flex min-h-0 flex-1 flex-col overflow-y-auto">
      <EmptyPage
        icon={TerminalWindowIcon}
        title={t("terminal.noShell")}
        text={t(ended ? "terminal.debugEnded" : "terminal.noShellBody")}
        framed
      >
        {problem ? <Problem problem={problem} /> : null}
        {waiting && !problem && !ended ? (
          <output className="text-sm text-secondary">{t("terminal.debugStarting")}</output>
        ) : (
          <Button size="sm" onClick={start}>
            {t("action.openDebugTerminal")}
          </Button>
        )}
        {dialog}
      </EmptyPage>
    </div>
  )
}

type KubectlTabProps = { tab: Extract<DockTab, { kind: "kubectl" }>; shown: boolean; focus: number }

const toolsOf = (project: string | undefined) =>
  project === undefined ? clusterToolsQuery : toolsQuery(project)

export function useTools(project: string | undefined, waiting = false) {
  const { data, error, isPending } = useQuery({
    ...toolsOf(project),
    refetchInterval: (query) =>
      waiting || query.state.data?.pods.some((p) => !p.ready) ? 1500 : 15_000,
  })
  return {
    ...toolsLauncher(data, error, useClusterAdmin()),
    isPending,
    pods: data?.pods ?? [],
    namespace: project ?? data?.namespace,
    listed: data?.available,
  }
}

/** Plans a tools pod: in a project as any change, for the cluster in a plan of its own. */
function useStartTools({ project, server }: KubectlTabProps["tab"], onApplied: () => void) {
  const t = useT()
  const planner = usePlanner(project ?? "", onApplied, true)
  const [cluster, setCluster] = useState(false)
  const direct = useMutation({
    mutationFn: applyClusterTools,
    onSuccess: onApplied,
    onSettled: refreshClusterTools,
  })
  if (project !== undefined)
    return {
      start: () =>
        planner.plan({
          title: t("action.openToolsTerminal"),
          changes: [{ op: "clusterTools" }],
          quiet: true,
        }),
      dialog: planner.dialog,
    }
  // One press opens a server's shell.
  if (server !== undefined)
    return {
      start: () => {
        if (!direct.isPending) direct.mutate()
      },
      starting: direct.isPending,
      dialog: direct.isError ? <Problem error={direct.error} /> : null,
    }
  return {
    start: () => setCluster(true),
    dialog: cluster ? (
      <ClusterToolsDialog onClose={() => setCluster(false)} onApplied={onApplied} />
    ) : null,
  }
}

/** kubectl and helm in a tools pod of the person's, in a project or for the whole cluster: planned
 * the first time, used again after. */
export function KubectlTab({ tab, shown, focus }: KubectlTabProps) {
  const t = useT()
  const { project, server } = tab
  const [waiting, setWaiting] = useState(false)
  const tools = useTools(project, waiting)
  const { pods, isPending, ready: canStart } = tools
  const [open, setOpen] = useState<string>()
  const [attempt, setAttempt] = useState(0)
  const { start, starting = false, dialog } = useStartTools(tab, () => setWaiting(true))
  const ready = pods.find((p) => p.ready)?.name
  const current = pods.find((p) => p.name === open)
  // A failed review returns no pods. Keep the existing socket until the list is known.
  const shownPod = tools.listed ? current?.name : open
  const failed = waiting ? pods.find((p) => p.problem)?.problem : undefined

  const attach = (name: string) => {
    setAttempt(attempt + 1)
    setOpen(name)
  }

  useEffect(() => {
    if (!canStart) {
      setWaiting(false)
      setOpen(undefined)
    } else if (waiting && ready) {
      setWaiting(false)
      setOpen(ready)
    }
  }, [canStart, waiting, ready])

  // Each ask from outside the tab, once the list is known.
  const answered = useRef(0)
  useEffect(() => {
    if (isPending || answered.current === tab.asked) return
    answered.current = tab.asked
    if (!canStart || waiting) return
    const named = pods.find((p) => p.name === tab.pod && p.ready)?.name
    const target = named ?? shownPod ?? ready
    if (target) setOpen(target)
    else start()
    // oxlint-disable-next-line react-hooks/exhaustive-deps -- answers the ask, once per ask
  }, [tab.asked, isPending, canStart])

  if (isPending) return <LoadingRows label={t("common.loading")} rows={2} />
  if (!canStart) return <NoTools notice={tools.notice} />
  if (shownPod)
    return (
      <>
        <RootNotice server={server} pod={current} />
        <Session
          url={toolsTerminalUrl(window.location, project, shownPod, server)}
          attempt={attempt}
          project={tools.namespace ?? ""}
          shown={shown}
          focus={focus}
          grant={project !== undefined}
          input={tab.input}
          onTyped={() => clearInput(tab.id)}
          onReconnect={() => setAttempt(attempt + 1)}
        />
      </>
    )
  return (
    <div className="flex min-h-0 flex-1 flex-col gap-4 overflow-y-auto p-4">
      {failed ? <Problem problem={failed} /> : null}
      {dialog}
      <StartTools tab={tab} onStart={start} starting={waiting || starting} />
      {pods.length > 0 && server === undefined ? (
        <ToolsPods project={project} pods={pods} onOpen={attach} />
      ) : null}
    </div>
  )
}

function NoTools({ notice }: { notice: ReturnType<typeof toolsLauncher>["notice"] }) {
  const t = useT()
  if (notice) return <ToolsOff notice={notice} />
  return (
    <EmptyPage
      icon={TerminalWindowIcon}
      title={t("tools.localTitle")}
      text={t("sentence.problem.badRequest.fix.toolsLocally")}
      framed
    />
  )
}

/** Above a server's shell, which stops with the tools pod it runs from. */
function RootNotice({ server, pod }: { server?: string; pod?: { stopsAt?: string | null } }) {
  const t = useT()
  const { locale } = useI18n()
  if (server === undefined) return null
  return (
    <p className="flex shrink-0 flex-wrap justify-between gap-x-4 border-b border-main px-4 py-2 type-meta text-secondary">
      <span className="text-pretty">{t("nodeShell.notice", server)}</span>
      {pod?.stopsAt ? <span>{t("tools.stopsAt", formatAgo(pod.stopsAt, locale))}</span> : null}
    </p>
  )
}

function StartTools({
  tab: { project, server },
  onStart,
  starting,
}: {
  tab: KubectlTabProps["tab"]
  onStart: () => void
  starting: boolean
}) {
  const t = useT()
  const button = (action: string) => (
    <Button size="sm" onClick={onStart} disabled={starting}>
      {starting ? t("tools.starting") : action}
    </Button>
  )
  if (server !== undefined)
    return (
      <EmptyPage icon={TerminalWindowIcon} title={t("nodeShell.about", server)} framed>
        {button(t("nodeShell.open"))}
      </EmptyPage>
    )
  return (
    <EmptyPage
      icon={TerminalWindowIcon}
      title={t("tools.terminal")}
      text={t(project === undefined ? "clusterTools.about" : "tools.about")}
      framed
    >
      {button(t("action.openToolsTerminal"))}
    </EmptyPage>
  )
}

/** The person's running tools pods in a project, or the cluster's, to use again or stop. */
export function ToolsPods({
  project,
  pods,
  onOpen,
}: {
  project: string | undefined
  pods: { name: string; ready: boolean; stopsAt?: string | null }[]
  onOpen?: (name: string) => void
}) {
  const t = useT()
  const { locale } = useI18n()
  const stop = useMutation({
    mutationFn: async (name: string) => {
      if (project === undefined) return deleteClusterTools(name)
      try {
        await zeabur.deleteToolsPod(project, name)
      } catch (error) {
        // Already gone: deleted once its terminals closed, or at its deadline.
        if (!isStatus(error, 404)) throw error
      }
    },
    onSettled: () => refresh(toolsOf(project)),
  })
  return (
    <section className="flex flex-col gap-2">
      <div className="px-2.5 pt-1.5">
        <SectionLabel>{t("tools.yours")}</SectionLabel>
      </div>
      {pods.map((pod) => {
        const stopping = stop.isPending && stop.variables === pod.name
        const connect = () => {
          if (onOpen) onOpen(pod.name)
          else if (project === undefined) openClusterKubectl({ pod: pod.name })
          else openKubectl(project, { pod: pod.name })
        }
        return (
          <ConnectRow
            key={pod.name}
            onConnect={pod.ready ? connect : undefined}
            action={
              <Button
                size="sm"
                variant="ghost"
                disabled={stopping}
                onClick={() => stop.mutate(pod.name)}
              >
                {t("tools.stop")}
              </Button>
            }
          >
            <RowText
              name={t(stopping ? "tools.stopping" : pod.ready ? "tools.ready" : "tools.starting")}
            >
              {pod.stopsAt ? t("tools.stopsAt", formatAgo(pod.stopsAt, locale)) : null}
            </RowText>
          </ConnectRow>
        )
      })}
      {stop.isError ? <Problem error={stop.error} /> : null}
    </section>
  )
}
