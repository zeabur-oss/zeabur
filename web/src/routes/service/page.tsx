import { More } from "@/components/bits"
import { useQuery } from "@tanstack/react-query"
import { toast } from "sonner"
import { getRouteApi, useBlocker } from "@tanstack/react-router"
import { useState, type ReactNode } from "react"
import ArrowClockwiseIcon from "~icons/ph/arrow-clockwise"
import ArrowSquareOutIcon from "~icons/ph/arrow-square-out"
import BracketsCurlyIcon from "~icons/ph/brackets-curly"
import ChartBarIcon from "~icons/ph/chart-bar"
import ClockCounterClockwiseIcon from "~icons/ph/clock-counter-clockwise"
import FolderIcon from "~icons/ph/folder"
import DotsThreeIcon from "~icons/ph/dots-three"
import GearSixIcon from "~icons/ph/gear-six"
import GlobeIcon from "~icons/ph/globe"
import InfoIcon from "~icons/ph/info"
import TextAlignLeftIcon from "~icons/ph/text-align-left"
import CopyIcon from "~icons/ph/copy"
import TrashIcon from "~icons/ph/trash"

import { isStatus, type Schemas } from "@/api/client"
import { useLogsReadable } from "@/api/logs-access"
import { evidenceQuery, projectQuery, queryClient } from "@/api/queries"
import { Column, LoadingRows, MissingIn, MissingProject } from "@/components/page"
import { describeDraft, useDraftEffect } from "@/components/plan/draft-words"
import { DraftProvider, useDraftState, type Draft } from "@/components/plan/draft"
import { RefreshItem } from "@/components/freshness"
import { GatedMenuItem, GateTip, useGates } from "@/components/gate"
import { usePlanner } from "@/components/plan/planner"
import { Problem } from "@/components/problem"
import { BuildWarning, refusedAmong, refusedElsewhere, RefusedSome } from "@/components/refused"
import type { Renaming } from "@/components/rename"
import { ServiceIcon } from "@/components/service-icon"
import { ServiceStatus } from "@/components/status"
import { LeaveDialog } from "@/components/leave-dialog"
import { Button } from "@zeabur-oss/design-system/components/button"
import { DraftBar } from "@zeabur-oss/design-system/components/draft-bar"
import { usePresence } from "@zeabur-oss/design-system/components/presence"
import {
  Menu,
  MenuContent,
  MenuItem,
  MenuSeparator,
  MenuTrigger,
} from "@zeabur-oss/design-system/components/menu"
import { Tooltip } from "@zeabur-oss/design-system/components/tooltip"
import { useT, writeSentence } from "@/i18n"
import { copyText } from "@/lib/copy"
import type { Icon } from "@/lib/icon"
import { edgesOf } from "@/model/connections"
import { serviceLink } from "@/lib/place"
import { buildDeletions } from "@/model/builds"
import { writeBundle } from "@/model/bundle"
import type { RequestSearch } from "@/model/request-log"
import {
  serviceTitle,
  eventsFor,
  serviceId,
  statusOf,
  type Project,
  type Service,
} from "@/model/service"
import { inServiceTabs, refusedPlaces, useProjectEvents } from "@/routes/project/data"
import {
  podSearch,
  serviceTabs,
  type DraftPart,
  type ServiceMode,
  type ServicePlace,
  type ServiceTab as Page,
} from "@/routes/search"
import { useServiceBuilds } from "@/routes/service/builds"
import { DeploymentsTab } from "@/routes/service/deployments"
import { FilesTab, type FilePlace } from "@/routes/service/files"
import { NetworkingTab } from "@/routes/service/networking"
import { RelatedServices } from "@/routes/service/related"
import { OverviewTab } from "@/routes/service/overview"
import { MetricsTab } from "@/routes/service/metrics"
import { ReplicasMenu } from "@/routes/service/replicas-menu"
import { PendingMark, SettingsTab } from "@/routes/service/settings-tab"
import { TaskRuns } from "@/routes/service/task-runs"
import { VariablesTab } from "@/routes/service/variables"
import { Events, Logs } from "@/routes/service/views"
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
const podTabs: readonly Page[] = ["logs", "deployments", "files"]

/** Logs need the right to read them. A CronJob has no replica between two runs, so its Files show
 * only when the row of a run that has one opened them. */
const tabsOf = (service: Service, open: Page, logs: boolean) =>
  serviceTabs.filter(
    (tab) =>
      (tab !== "logs" || logs) &&
      (tab !== "files" || service.kind !== "CronJob" || open === "files"),
  )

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
  if (view.isError)
    return (
      <Column>
        {isStatus(view.error, 404) ? (
          <MissingProject project={project} />
        ) : (
          <Problem error={view.error} />
        )}
      </Column>
    )
  if (!service)
    return (
      <Column>
        <MissingIn project={project} title={t("service.notFound")} />
      </Column>
    )
  return <ServiceView project={project} service={service} data={view.data} />
}

/** Two apps can share a label, so the resource name stays in sight under another title. */
const kindOf = (service: Service) =>
  serviceTitle(service) === service.name ? undefined : service.name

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
  const events = useProjectEvents(project)
  const edges = edgesOf(data)
  const mine = eventsFor(events, service)
  const logs = useLogsReadable(project)
  const tab: Page = search.tab === "logs" && !logs ? "overview" : (search.tab ?? "overview")
  const mode = search.mode
  const fresh = useQuery(projectQuery(project))
  const go = (place: ServicePlace, pod?: string) =>
    void navigate(serviceLink(project, service, { tab: place, pod }))
  const setTab = (next: Page) =>
    void navigate({
      search: (previous) => ({
        ...previous,
        tab: next === "overview" ? undefined : next,
        mode: undefined,
        pod: podTabs.includes(next) ? previous.pod : undefined,
        previous: undefined,
        container: undefined,
        path: undefined,
        file: undefined,
      }),
      hash: "",
    })
  const setMode = (next?: ServiceMode) =>
    void navigate({
      search: (previous) => ({ ...previous, mode: next }),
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
  const restartable =
    service.kind === "Deployment" || service.kind === "StatefulSet" || service.kind === "DaemonSet"
  const draft = useDraftState()
  const pending = usePresence<HTMLDivElement>(draft.count > 0 || draft.blocked !== undefined)
  const reviewer = usePlanner(project, draft.applied, true)
  const unsaved = draft.count > 0
  // Tabs change only the search; leaving the service is what loses the edits.
  const leaving = useBlocker({
    shouldBlockFn: ({ current, next }) => unsaved && current.pathname !== next.pathname,
    enableBeforeUnload: () => unsaved,
    withResolver: true,
  })
  const planner = usePlanner(project)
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
        ...buildDeletions(service, data.services, serviceBuilds.builds.data?.builds ?? []),
      ],
    })
  const restart = restartable
    ? () =>
        planner.plan({
          title: t("title.restart", service.name),
          changes: [
            {
              op: "restart",
              workload: { kind: service.kind, name: service.name },
            },
          ],
        })
    : undefined
  const id = `${service.kind}/${service.name}`
  const shown = tabsOf(service, tab, logs)
  const pendingIn = new Set(draft.parts.map((part) => tabOfPart[part]))
  const kept = (value: Page) => editing.includes(value) && opened.includes(value)
  const say = () => toast.success(t("common.copied"))
  const copyName = () => copyText(id.toLowerCase(), say)
  const copyDiagnosis = async () => {
    try {
      const bundle = await queryClient.query(evidenceQuery(project, service.kind, service.name))
      await copyText(
        writeBundle(bundle.markdown, (sentence) => writeSentence(t, sentence)),
        say,
      )
    } catch {
      toast.error(t("diagnosis.copyFailed"))
    }
  }

  const panels: Record<Page, () => ReactNode> = {
    overview: () => (
      <OverviewTab
        project={project}
        service={service}
        services={data.services}
        network={data}
        edges={edges}
        events={mine}
        onTab={go}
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
      />
    ),
    deployments: () => {
      return mode === "events" ? (
        <Events
          events={mine}
          pod={search.pod}
          unreadable={unreadable}
          views={<More onClick={() => setMode(undefined)}>{t("deployments.see")}</More>}
          onPod={setPod}
        />
      ) : (
        <div className="flex flex-col gap-6">
          {service.kind === "CronJob" ? <TaskRuns project={project} service={service} /> : null}
          <DeploymentsTab project={project} service={service} events={mine} onTab={go} />
        </div>
      )
    },
    usage: () => <MetricsTab project={project} service={service} />,
    networking: () => (
      <div key={draft.generation} className="flex flex-col gap-6">
        <NetworkingTab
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
    files: () => <FilesTab project={project} service={service} at={at} onGo={openFiles} />,
    settings: () => (
      <SettingsTab
        project={project}
        service={service}
        network={data}
        unreadable={unreadable}
        mode={mode}
        onMode={setMode}
        onDelete={planDeletion}
      />
    ),
  }
  const tabs: ShellTab<Page>[] = serviceTabs.map((id) => ({
    id,
    icon: tabIcons[id],
    label: t(id === "deployments" && service.kind === "CronJob" ? "tasks.runs" : `tab.${id}`),
    when: shown.includes(id),
    mark: pendingIn.has(id) ? <PendingMark /> : undefined,
    keepMounted: kept(id),
    render: panels[id],
  }))

  return (
    <DraftProvider draft={draft}>
      <StoreShell
        project={project}
        icon={<ServiceIcon service={service} size="lg" />}
        renaming={renamingOf(service)}
        kind={kindOf(service)}
        state={<ServiceStatus status={statusOf(service)} swap />}
        updatedAt={fresh.dataUpdatedAt}
        failed={fresh.isRefetchError}
        actions={
          <>
            <ReplicasMenu project={project} service={service} onTab={go} />
            <ServiceActions
              project={project}
              service={service}
              updatedAt={fresh.dataUpdatedAt}
              onRestart={restart}
              onDelete={planDeletion}
              onCopyDiagnosis={() => void copyDiagnosis()}
              onCopyName={() => void copyName()}
            />
          </>
        }
        banner={
          <>
            <BuildWarning
              stale={serviceBuilds.builds.stale}
              errors={[...unreadable, ...serviceBuilds.builds.errors]}
            />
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
        {planner.dialog}
        {deleter.dialog}
        {reviewer.dialog}
        {leaving.status === "blocked" ? (
          <LeaveDialog onStay={leaving.reset} onLeave={leaving.proceed}>
            {t("draft.leaveBody", draft.count)}
          </LeaveDialog>
        ) : null}
      </StoreShell>
    </DraftProvider>
  )
}

function ServiceActions({
  project,
  service,
  updatedAt,
  onRestart,
  onDelete,
  onCopyDiagnosis,
  onCopyName,
}: {
  project: string
  service: Service
  updatedAt: number
  onRestart?: () => void
  onDelete: () => void
  onCopyDiagnosis: () => void
  onCopyName: () => void
}) {
  const t = useT()
  const gates = useGates(project)
  return (
    <>
      {onRestart ? (
        <>
          <GateTip gate={gates("changeServices")} className="max-sm:hidden">
            <Button variant="outline" size="sm" className="max-sm:hidden" onClick={onRestart}>
              <ArrowClockwiseIcon aria-hidden="true" data-icon="inline-start" />
              {t("ops.restart")}
            </Button>
          </GateTip>
          <GateTip gate={gates("changeServices")} className="sm:hidden">
            <Button
              variant="outline"
              size="icon-sm"
              className="sm:hidden"
              aria-label={t("ops.restart")}
              onClick={onRestart}
            >
              <ArrowClockwiseIcon aria-hidden="true" />
            </Button>
          </GateTip>
        </>
      ) : null}
      <Menu>
        <MenuTrigger
          render={<Button variant="outline" size="icon-sm" aria-label={t("service.more")} />}
        >
          <DotsThreeIcon aria-hidden="true" />
        </MenuTrigger>
        <MenuContent className="min-w-64">
          <RefreshItem project={project} updatedAt={updatedAt} />
          <MenuItem onClick={onCopyDiagnosis}>
            <CopyIcon aria-hidden="true" />
            {t("diagnosis.copy")}
          </MenuItem>
          <MenuItem onClick={onCopyName}>
            <CopyIcon aria-hidden="true" />
            {t("service.copyName")}
          </MenuItem>
          {service.documentation ? (
            <MenuItem
              render={<a href={service.documentation} target="_blank" rel="noreferrer noopener" />}
            >
              <ArrowSquareOutIcon aria-hidden="true" />
              {t("overview.documentation")}
              <span className="sr-only"> {t("common.newTab")}</span>
            </MenuItem>
          ) : null}
          <MenuSeparator />
          {service.provenance.tool ? (
            <Tooltip content={t("common.managedByDetail", service.provenance.tool)}>
              <MenuItem disabled>
                <TrashIcon aria-hidden="true" />
                {t("service.delete")}
              </MenuItem>
            </Tooltip>
          ) : (
            <GatedMenuItem gate={gates("deleteServices")} onClick={onDelete}>
              <TrashIcon aria-hidden="true" />
              {t("service.delete")}
            </GatedMenuItem>
          )}
        </MenuContent>
      </Menu>
    </>
  )
}

/** `value`, or while `current` is false what it was when that was last true. */
function useLast<T extends Record<string, unknown>>(value: T, current: boolean): T {
  const [last, setLast] = useState(value)
  if (current && Object.keys(value).some((key) => value[key] !== last[key])) setLast(value)
  return last
}

function DraftDetail({ detail, effect }: { detail?: string; effect?: string }) {
  return (
    <>
      {detail}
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
  const { label, detail } = describeDraft(t, draft, service)
  const effect = useDraftEffect(project, service, draft)
  // While it fades out after Discard or Apply, it keeps saying what it held.
  const shown = useLast({ label, detail, effect }, draft.count > 0 || draft.blocked !== undefined)
  // The wrapper sticks in the bar's place, so it can fade the bar in and out.
  return (
    <div {...presence} className="sticky bottom-3 z-10 mt-6 overlay-motion">
      <DraftBar
        label={shown.label}
        detail={<DraftDetail detail={shown.detail} effect={shown.effect} />}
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
