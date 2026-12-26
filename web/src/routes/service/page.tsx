import { useQuery } from "@tanstack/react-query"
import { getRouteApi, useBlocker } from "@tanstack/react-router"
import { useState, type ReactNode } from "react"
import BracketsCurlyIcon from "~icons/ph/brackets-curly"
import ChartBarIcon from "~icons/ph/chart-bar"
import ClockCounterClockwiseIcon from "~icons/ph/clock-counter-clockwise"
import FolderIcon from "~icons/ph/folder"
import GearSixIcon from "~icons/ph/gear-six"
import GlobeIcon from "~icons/ph/globe"
import InfoIcon from "~icons/ph/info"
import TextAlignLeftIcon from "~icons/ph/text-align-left"

import { isStatus, type Schemas, isUnread } from "@/api/client"
import { useLogsReadable } from "@/api/logs-access"
import { projectQuery } from "@/api/queries"
import { Column, LoadingRows, MissingIn, MissingProject } from "@/components/page"
import { describeDraft, useDraftEffect } from "@/components/plan/draft-words"
import { DraftEdits } from "@/components/plan/draft-edits"
import { DraftProvider, useDraftState, type Draft, type SaidEdit } from "@/components/plan/draft"
import { usePlanner } from "@/components/plan/planner"
import { Problem } from "@/components/problem"
import {
  BuildWarning,
  refusedAmong,
  refusedElsewhere,
  RefusedSome,
  UnreadKinds,
} from "@/components/refused"
import { useNameEdit, type Renaming } from "@/components/rename"
import { ServiceBarState } from "@/components/status"
import { ServiceIcon } from "@/components/service-icon"
import { LeaveDialog } from "@/components/leave-dialog"
import { Button } from "@zeabur-oss/design-system/components/button"
import { DraftBar } from "@zeabur-oss/design-system/components/draft-bar"
import { usePresence } from "@zeabur-oss/design-system/components/presence"
import { useT } from "@/i18n"
import type { Icon } from "@/lib/icon"
import { edgesOf } from "@/model/connections"
import { serviceLink } from "@/lib/place"
import type { RequestSearch } from "@/model/request-log"
import {
  eventObjects,
  needsAttention,
  serviceId,
  statusOf,
  type Project,
  type Service,
} from "@/model/service"
import { inServiceTabs, refusedPlaces } from "@/routes/project/data"
import {
  podSearch,
  serviceTabs,
  type DraftPart,
  type ServicePlace,
  type ServiceTab as Page,
} from "@/routes/search"
import { ServiceAddress, ServiceButtons, ServiceSince } from "@/routes/service/bar"
import { useServiceBuilds } from "@/routes/service/builds"
import { DeploymentsTab } from "@/routes/service/deployments"
import { FilesTab, type FilePlace } from "@/routes/service/files"
import { NetworkingTab } from "@/routes/service/networking"
import { RelatedServices } from "@/routes/service/related"
import { FindingsView } from "@/routes/service/findings"
import { OverviewTab } from "@/routes/service/overview"
import { MetricsTab } from "@/routes/service/metrics"
import { PendingMark, SettingsTab } from "@/routes/service/settings-tab"
import { TaskRuns } from "@/routes/service/task-runs"
import { VariablesTab } from "@/routes/service/variables"
import { Logs } from "@/routes/service/views"
import { StoreShell, type ShellTab } from "@/routes/store/shell"

const tabIcons: Record<Page, Icon> = {
  overview: InfoIcon,
  logs: TextAlignLeftIcon,
  deployments: ClockCounterClockwiseIcon,
  usage: ChartBarIcon,
  networking: GlobeIcon,
  variables: BracketsCurlyIcon,
  files: FolderIcon,
  settings: GearSixIcon,
}

/** The tab that holds each part a pending edit belongs to. */
const tabOfPart: Record<DraftPart, Page> = {
  networking: "networking",
  variables: "variables",
  "display-name": "settings",
  build: "settings",
  images: "settings",
  updates: "settings",
  schedule: "settings",
  compute: "settings",
  "health-checks": "settings",
  storage: "settings",
  security: "settings",
  tasks: "settings",
}

/** Tabs whose forms keep what was typed while another tab is shown. */
const editing: readonly Page[] = ["networking", "variables", "settings"]

/** Tabs that show one replica and keep it when another of them opens. */
const podTabs: readonly Page[] = ["logs", "files"]

/** A CronJob has no replica between two runs, so its Files show only when the row of a run that has
 * one opened them. */
const tabsOf = (service: Service, open: Page) =>
  serviceTabs.filter((tab) => tab !== "files" || service.kind !== "CronJob" || open === "files")

const route = getRouteApi("/projects/$project/services/$kind/$name")

const workloadResource: Record<Service["kind"], Schemas.ResourceRef> = {
  Deployment: { group: "apps", version: "v1", resource: "deployments" },
  StatefulSet: { group: "apps", version: "v1", resource: "statefulsets" },
  DaemonSet: { group: "apps", version: "v1", resource: "daemonsets" },
  Job: { group: "batch", version: "v1", resource: "jobs" },
  CronJob: { group: "batch", version: "v1", resource: "cronjobs" },
}

export function ServicePage() {
  const t = useT()
  const { project, kind, name } = route.useParams()
  const view = useQuery({ ...projectQuery(project), select: undefined })
  const service = view.data?.services.find((s) => serviceId(s) === `${kind}/${name}`)

  if (view.isPending)
    return (
      <Column>
        <LoadingRows label={t("common.loading")} rows={6} />
      </Column>
    )
  if (isUnread(view))
    return (
      <Column>
        {isStatus(view.error, 404) ? (
          <MissingProject project={project} />
        ) : (
          <Problem error={view.error} />
        )}
      </Column>
    )
  if (!service) {
    const plural = workloadResource[kind as Service["kind"]]?.resource
    const unread = view.data.errors.filter((e) => e.details?.kind === plural)
    return (
      <Column>
        {unread.length > 0 ? (
          <UnreadKinds errors={unread} />
        ) : (
          <MissingIn project={project} title={t("service.notFound")} />
        )}
      </Column>
    )
  }
  return <ServiceView project={project} service={service} data={view.data} />
}

const renamingOf = (service: Service): Renaming => ({
  name: service.name,
  displayName: service.displayName,
  fallback: service.appName ?? service.name,
  tool: service.provenance.tool,
  action: "changeServices",
  change: (displayName) => ({
    op: "setServiceDisplayName",
    workload: { kind: service.kind, name: service.name },
    displayName,
  }),
})

/** The search of another tab, without what only the last one used. */
const tabSearch = (next: Page, pod?: string) => ({
  tab: next === "overview" ? undefined : next,
  mode: undefined,
  pod: podTabs.includes(next) ? pod : undefined,
  previous: undefined,
  container: undefined,
  path: undefined,
  file: undefined,
})

function useTabLabel(project: string, service: Service) {
  const t = useT()
  const logs = useLogsReadable(project)
  return (id: Page) => {
    if (id === "deployments" && service.kind === "CronJob") return t("tasks.runs")
    return t(id === "logs" && !logs ? "tab.events" : `tab.${id}`)
  }
}

function ServiceView({
  project,
  service,
  data,
}: {
  project: string
  service: Service
  data: Project & {
    extensions?: Schemas.ProjectExtensions
    errors: Schemas.Status[]
  }
}) {
  const t = useT()
  const search = route.useSearch()
  const navigate = route.useNavigate()
  const edges = edgesOf(data)
  const about = eventObjects(service)
  const tabLabel = useTabLabel(project, service)
  const tab: Page = search.tab ?? "overview"
  const fresh = useQuery(projectQuery(project))
  const go = (place: ServicePlace, pod?: string) =>
    void navigate(serviceLink(project, service, { tab: place, pod }))
  const openDomain = (domain: string) =>
    void navigate({ search: { tab: "networking", domain }, hash: "" })
  const setTab = (next: Page) =>
    void navigate({
      search: (previous) => ({ ...previous, ...tabSearch(next, previous.pod) }),
      hash: "",
    })
  const setPod = (pod?: string) =>
    void navigate({
      search: podSearch(pod),
      replace: true,
    })
  const at: FilePlace = {
    pod: search.pod,
    container: search.container,
    path: search.path,
    file: search.file,
  }
  const openFiles = (place: FilePlace) =>
    void navigate({ search: (previous) => ({ ...previous, ...place }) })
  const setPrevious = (previous?: boolean) =>
    void navigate({
      search: (now) => ({ ...now, previous, source: undefined, request: undefined }),
      replace: true,
    })
  const setRequests = (change: RequestSearch) =>
    void navigate({ search: (now) => ({ ...now, ...change }), replace: true })
  const unreadable = data.errors
  const draft = useDraftState()
  const pending = usePresence<HTMLDivElement>(draft.count > 0 || draft.blocked !== undefined)
  const reviewer = usePlanner(project, draft.applied, true)
  const deleter = usePlanner(
    project,
    () =>
      void navigate({
        to: "/projects/$project",
        params: { project },
        search: {},
      }),
  )
  // A form keeps what was typed while another tab is shown, until the draft is applied or dropped.
  const [opened, setOpened] = useState<readonly Page[]>([tab])
  if (!opened.includes(tab)) setOpened([...opened, tab])
  const serviceBuilds = useServiceBuilds(project, service)
  const planDeletion = () =>
    deleter.plan({
      title: t("title.delete", service.kind, service.name),
      changes: [
        {
          op: "delete",
          resource: workloadResource[service.kind],
          name: service.name,
          owned: true,
        },
      ],
    })
  const edit = useNameEdit(project, renamingOf(service))
  const pendingIn = new Set(draft.parts.map((part) => tabOfPart[part]))
  const kept = (value: Page) => editing.includes(value) && opened.includes(value)

  const panels: Record<Page, () => ReactNode> = {
    overview: () =>
      search.mode === "findings" ? (
        <FindingsView project={project} service={service} onTab={go} />
      ) : (
        <OverviewTab
          key={serviceId(service)}
          project={project}
          service={service}
          services={data.services}
          network={data}
          edges={edges}
          unreadable={unreadable}
          onTab={go}
          onDomain={openDomain}
        />
      ),
    logs: () => (
      <Logs
        project={project}
        service={service}
        pod={search.pod}
        onPodChange={setPod}
        container={search.container}
        previous={search.previous}
        onPreviousChange={setPrevious}
        search={search}
        onSearch={setRequests}
        about={about}
        unreadable={unreadable}
      />
    ),
    deployments: () => (
      <div className="flex flex-col gap-6">
        {service.kind === "CronJob" ? <TaskRuns project={project} service={service} /> : null}
        <DeploymentsTab project={project} service={service} onTab={go} />
      </div>
    ),
    usage: () => <MetricsTab project={project} service={service} />,
    networking: () => (
      <div key={draft.generation} className="flex flex-col gap-6">
        <NetworkingTab
          shown={tab === "networking"}
          project={project}
          service={service}
          services={data.services}
          network={data}
          reachability={data.extensions?.networkPolicy ?? undefined}
          unreadable={unreadable}
        />
        <RelatedServices project={project} service={service} data={data} />
      </div>
    ),
    variables: () => (
      <div key={draft.generation} className="flex flex-col gap-6">
        <VariablesTab
          project={project}
          service={service}
          edges={edges.filter((e) => e.from === serviceId(service))}
          refused={refusedAmong(unreadable, refusedPlaces.config)}
        />
      </div>
    ),
    files: () => (
      <FilesTab
        project={project}
        service={service}
        refused={refusedAmong(unreadable, ["pods"])}
        at={at}
        onGo={openFiles}
      />
    ),
    settings: () => (
      <SettingsTab
        project={project}
        service={service}
        network={data}
        unreadable={unreadable}
        onDelete={planDeletion}
      />
    ),
  }
  const tabs: ShellTab<Page>[] = tabsOf(service, tab).map((id) => ({
    id,
    icon: tabIcons[id],
    label: tabLabel(id),
    mark: pendingIn.has(id) ? <PendingMark /> : undefined,
    keepMounted: kept(id),
    render: panels[id],
  }))

  return (
    <DraftProvider draft={draft}>
      <StoreShell
        icon={<ServiceIcon service={service} size="lg" />}
        edit={edit}
        state={<ServiceBarState status={statusOf(service)} />}
        since={<ServiceSince project={project} service={service} />}
        failing={needsAttention(statusOf(service))}
        address={
          <ServiceAddress service={service} network={data} unreadable={unreadable} onTab={go} />
        }
        actions={
          <ServiceButtons
            project={project}
            service={service}
            network={data}
            onTab={go}
            updatedAt={fresh.dataUpdatedAt}
            edit={edit}
            onDelete={planDeletion}
          />
        }
        banner={
          <>
            <BuildWarning errors={[...unreadable, ...serviceBuilds.builds.errors]} />
            <RefusedSome errors={refusedElsewhere(unreadable, inServiceTabs)} />
          </>
        }
        tab={tab}
        tabs={tabs}
        tabsLabel={t("service.tabs")}
        onTab={setTab}
      >
        {pending.mounted ? (
          <PendingChanges
            project={project}
            service={service}
            draft={draft}
            presence={pending.props}
            onReview={() =>
              reviewer.plan({
                title: t("draft.title", service.name),
                changes: draft.withHeld(),
                notes: draft.notes.length > 0 ? draft.notes : undefined,
                service: { kind: service.kind, name: service.name },
              })
            }
          />
        ) : null}
        {deleter.dialog}
        {reviewer.dialog}
        <Unsaved count={draft.count} />
      </StoreShell>
    </DraftProvider>
  )
}

/** Asks before the edits are lost: tabs change only the search, leaving the service loses them. */
function Unsaved({ count }: { count: number }) {
  const t = useT()
  const unsaved = count > 0
  const leaving = useBlocker({
    shouldBlockFn: ({ current, next }) => unsaved && current.pathname !== next.pathname,
    enableBeforeUnload: () => unsaved,
    withResolver: true,
  })
  if (leaving.status !== "blocked") return null
  return (
    <LeaveDialog onStay={leaving.reset} onLeave={leaving.proceed}>
      {t("draft.leaveBody", count)}
    </LeaveDialog>
  )
}

/** `value`, or while `current` is false what it was when that was last true. */
function useLast<T extends Record<string, unknown>>(value: T, current: boolean): T {
  const [last, setLast] = useState(value)
  if (current && JSON.stringify(value) !== JSON.stringify(last)) setLast(value)
  return last
}

function DraftDetail({ edits, effect }: { edits: SaidEdit[]; effect?: string }) {
  return (
    <>
      <DraftEdits edits={edits} />
      {effect ? <span className="block whitespace-normal">{effect}</span> : null}
    </>
  )
}

function PendingChanges({
  project,
  service,
  draft,
  presence,
  onReview,
}: {
  project: string
  service: Service
  draft: Draft
  presence: ReturnType<typeof usePresence<HTMLDivElement>>["props"]
  onReview: () => void
}) {
  const t = useT()
  const { label, edits } = describeDraft(t, draft, service)
  const effect = useDraftEffect(project, service, draft)
  // While it fades out after Discard or Apply, it keeps saying what it held.
  const shown = useLast({ label, edits, effect }, draft.count > 0 || draft.blocked !== undefined)
  // The wrapper sticks in the bar's place, so it can fade the bar in and out.
  return (
    <div {...presence} className="sticky bottom-3 z-10 mt-6 overlay-motion">
      <DraftBar
        label={shown.label ?? <DraftEdits edits={shown.edits} />}
        detail={<DraftDetail edits={shown.label ? shown.edits : []} effect={shown.effect} />}
        blocked={draft.blocked}
        actions={
          <>
            <Button variant="ghost" size="sm" onClick={draft.discard}>
              {t("draft.discard")}
            </Button>
            <Button size="sm" onClick={onReview} disabled={draft.blocked !== undefined}>
              {t("draft.review")}
            </Button>
          </>
        }
      />
    </div>
  )
}
