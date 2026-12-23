import { useQuery } from "@tanstack/react-query"
import { toast } from "sonner"
import { getRouteApi, useBlocker } from "@tanstack/react-router"
import { useState, type ReactNode } from "react"
import ArrowClockwiseIcon from "~icons/ph/arrow-clockwise"
import BracketsCurlyIcon from "~icons/ph/brackets-curly"
import ChartBarIcon from "~icons/ph/chart-bar"
import ClockCounterClockwiseIcon from "~icons/ph/clock-counter-clockwise"
import FolderIcon from "~icons/ph/folder"
import DotsThreeIcon from "~icons/ph/dots-three"
import GearSixIcon from "~icons/ph/gear-six"
import GlobeIcon from "~icons/ph/globe"
import HammerIcon from "~icons/ph/hammer"
import InfoIcon from "~icons/ph/info"
import TerminalWindowIcon from "~icons/ph/terminal-window"
import TextAlignLeftIcon from "~icons/ph/text-align-left"
import CopyIcon from "~icons/ph/copy"
import TrashIcon from "~icons/ph/trash"

import type { Schemas } from "@/api/client"
import { useLogsReadable } from "@/api/logs-access"
import { evidenceQuery, projectQuery, queryClient } from "@/api/queries"
import { Column, LoadingRows } from "@/components/page"
import { describeDraft, DraftProvider, useDraftState, type Draft } from "@/components/plan/draft"
import { GatedMenuItem, GateTip, useGates } from "@/components/gate"
import { usePlanner } from "@/components/plan/planner"
import { Problem } from "@/components/problem"
import { refusedAmong, refusedElsewhere, RefusedSome } from "@/components/refused"
import { ServiceIcon } from "@/components/service-icon"
import { ServiceStatus } from "@/components/status"
import { Button } from "@zeabur-oss/design-system/components/button"
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogTitle,
} from "@zeabur-oss/design-system/components/dialog"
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
import type { Icon } from "@/lib/icon"
import { edgesOf } from "@/model/connections"
import { openShell } from "@/lib/dock"
import { serviceLink } from "@/lib/place"
import { buildDeletions } from "@/model/builds"
import { writeBundle } from "@/model/bundle"
import {
  serviceTitle,
  eventsFor,
  isTask,
  serviceId,
  statusOf,
  type Project,
  type Service,
} from "@/model/service"
import { inServiceTabs, refusedPlaces, useProjectEvents } from "@/routes/project/data"
import {
  serviceTabs,
  type DraftPart,
  type ServiceMode,
  type ServicePlace,
  type ServiceTab as Page,
} from "@/routes/search"
import { BuildsTab, useServiceBuilds } from "@/routes/service/builds"
import { DeploymentsTab } from "@/routes/service/deployments"
import { FilesTab } from "@/routes/service/files"
import { NetworkingTab } from "@/routes/service/networking"
import { OverviewTab } from "@/routes/service/overview"
import { MetricsTab } from "@/routes/service/metrics"
import { PendingMark, SettingsTab } from "@/routes/service/settings-tab"
import { VariablesTab } from "@/routes/service/variables"
import { Events, Logs, ModeSwitch } from "@/routes/service/views"
import { StoreShell, type ShellTab } from "@/routes/store/shell"

const tabIcons: Record<Page, Icon> = {
  overview: InfoIcon,
  logs: TextAlignLeftIcon,
  deployments: ClockCounterClockwiseIcon,
  builds: HammerIcon,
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
        <Problem error={view.error} />
      </Column>
    )
  if (!service)
    return (
      <Column>
        <p className="text-sm text-muted-foreground">{t("service.notFound")}</p>
      </Column>
    )
  return <ServiceView project={project} service={service} data={view.data} />
}

/** Keep the resource name visible under a custom title, including when two apps share a label. */
function serviceHeading(service: Service) {
  const name = serviceTitle(service)
  return { name, kind: name === service.name ? undefined : service.name }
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
        pod:
          next === "logs" || next === "deployments" || next === "files" ? previous.pod : undefined,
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
      search: (previous) => ({ ...previous, pod: pod || undefined }),
      replace: true,
    })
  const unreadable = data.errors
  const restartable =
    service.kind === "Deployment" || service.kind === "StatefulSet" || service.kind === "DaemonSet"
  const draft = useDraftState()
  const pending = usePresence<HTMLDivElement>(
    draft.count > 0 || draft.editing || draft.blocked !== undefined,
  )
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
  // Builds shows only for a service a Zeabur Builder Build makes an image of.
  const built = serviceBuilds.built.length > 0
  const shown = serviceTabs.filter(
    (value) => (value !== "builds" || built || tab === "builds") && (value !== "logs" || logs),
  )
  const pendingIn = new Set(draft.parts.map((part) => tabOfPart[part]))
  const kept = (value: Page) => editing.includes(value) && opened.includes(value)
  const copyName = () =>
    navigator.clipboard.writeText(id.toLowerCase()).then(
      () => toast.success(t("common.copied")),
      () => undefined,
    )
  const copyDiagnosis = async () => {
    try {
      const bundle = await queryClient.query(evidenceQuery(project, service.kind, service.name))
      await navigator.clipboard.writeText(
        writeBundle(bundle.markdown, (sentence) => writeSentence(t, sentence)),
      )
      toast.success(t("common.copied"))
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
    logs: () => <Logs project={project} service={service} pod={search.pod} onPodChange={setPod} />,
    deployments: () => (
      <div className="flex flex-col gap-6">
        <ModeSwitch tab="deployments" mode={mode} onMode={setMode} />
        {mode === "events" ? (
          <Events events={mine} pod={search.pod} unreadable={unreadable} onPod={setPod} />
        ) : (
          <DeploymentsTab
            project={project}
            service={service}
            events={mine}
            onEvents={() => go("events")}
          />
        )}
      </div>
    ),
    builds: () => <BuildsTab project={project} service={service} />,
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
      <FilesTab project={project} service={service} pod={search.pod} onPodChange={setPod} />
    ),
    settings: () => (
      <SettingsTab
        project={project}
        service={service}
        network={data}
        unreadable={unreadable}
        mode={mode}
        onMode={setMode}
      />
    ),
  }
  const tabs: ShellTab<Page>[] = serviceTabs.map((id) => ({
    id,
    icon: tabIcons[id],
    label: t(`tab.${id}`),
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
        {...serviceHeading(service)}
        state={
          <>
            <ServiceStatus status={statusOf(service)} counts swap />
            {statusOf(service).unchecked ? (
              <Tooltip content={t("status.uncheckedHint")}>
                <Button variant="muted" size="icon-xs" aria-label={t("status.uncheckedHint")}>
                  <InfoIcon aria-hidden="true" />
                </Button>
              </Tooltip>
            ) : null}
          </>
        }
        created={service.createdAt}
        updatedAt={fresh.dataUpdatedAt}
        failed={fresh.isRefetchError}
        actions={
          <ServiceActions
            project={project}
            service={service}
            pod={search.pod}
            onRestart={restart}
            onDelete={planDeletion}
            onCopyDiagnosis={() => void copyDiagnosis()}
            onCopyName={() => void copyName()}
          />
        }
        banner={<RefusedSome errors={refusedElsewhere(unreadable, inServiceTabs)} />}
        tab={tab}
        tabs={tabs}
        tabsLabel={t("service.tabs")}
        onTab={setTab}
      >
        {pending.mounted ? (
          <PendingChanges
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
          <LeaveDialog count={draft.count} onStay={leaving.reset} onLeave={leaving.proceed} />
        ) : null}
      </StoreShell>
    </DraftProvider>
  )
}

function ServiceActions({
  project,
  service,
  pod,
  onRestart,
  onDelete,
  onCopyDiagnosis,
  onCopyName,
}: {
  project: string
  service: Service
  pod?: string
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
      {isTask(service.kind) ? null : (
        <>
          <GateTip gate={gates("openTerminal")} className="max-sm:hidden">
            <Button
              variant="outline"
              size="sm"
              className="max-sm:hidden"
              onClick={() => openShell(project, service, pod)}
            >
              <TerminalWindowIcon aria-hidden="true" data-icon="inline-start" />
              {t("tab.terminal")}
            </Button>
          </GateTip>
          <GateTip gate={gates("openTerminal")} className="sm:hidden">
            <Button
              variant="outline"
              size="icon-sm"
              className="sm:hidden"
              aria-label={t("tab.terminal")}
              onClick={() => openShell(project, service, pod)}
            >
              <TerminalWindowIcon aria-hidden="true" />
            </Button>
          </GateTip>
        </>
      )}
      <Menu>
        <MenuTrigger
          render={<Button variant="outline" size="icon-sm" aria-label={t("service.more")} />}
        >
          <DotsThreeIcon aria-hidden="true" />
        </MenuTrigger>
        <MenuContent>
          <MenuItem onClick={onCopyDiagnosis}>
            <CopyIcon aria-hidden="true" />
            {t("diagnosis.copy")}
          </MenuItem>
          <MenuItem onClick={onCopyName}>
            <CopyIcon aria-hidden="true" />
            {t("service.copyName")}
          </MenuItem>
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

function PendingChanges({
  draft,
  presence,
  onReview,
}: {
  draft: Draft
  presence: ReturnType<typeof usePresence<HTMLDivElement>>["props"]
  onReview: () => void
}) {
  const t = useT()
  const detail = describeDraft(t, draft)
  // While it fades out after Discard or Apply, it keeps saying what it held.
  const editing = draft.editing
  const [shown, setShown] = useState({ count: draft.count, detail, editing })
  if (
    (draft.count > 0 || editing || draft.blocked !== undefined) &&
    (draft.count !== shown.count || detail !== shown.detail || editing !== shown.editing)
  )
    setShown({ count: draft.count, detail, editing })
  // The wrapper sticks in the bar's place, so it can fade the bar in and out.
  return (
    <div {...presence} className="sticky bottom-3 z-10 mt-6 overlay-motion">
      <DraftBar
        label={shown.editing && shown.count === 0 ? t("draft.none") : t("draft.count", shown.count)}
        detail={shown.count > 0 ? shown.detail : undefined}
        blocked={draft.blocked}
        actions={
          <>
            <Button variant="ghost" size="sm" onClick={draft.discard}>
              {shown.editing && shown.count === 0 ? t("edit.cancel") : t("draft.discard")}
            </Button>
            {shown.count === 0 ? null : (
              <Button size="sm" onClick={onReview} disabled={draft.blocked !== undefined}>
                {shown.editing ? t("draft.save") : t("draft.review")}
              </Button>
            )}
          </>
        }
      />
    </div>
  )
}

function LeaveDialog({
  count,
  onStay,
  onLeave,
}: {
  count: number
  onStay: () => void
  onLeave: () => void
}) {
  const t = useT()
  return (
    <Dialog open onOpenChange={(open) => (open ? undefined : onStay())}>
      <DialogContent variant="compact">
        <div className="flex flex-col gap-2 px-5 pt-4 pb-3">
          <DialogTitle>{t("draft.leaveTitle")}</DialogTitle>
          <DialogDescription>{t("draft.leaveBody", count)}</DialogDescription>
        </div>
        <div className="flex justify-end gap-2 border-t px-5 py-3">
          <Button variant="ghost" size="sm" onClick={onStay}>
            {t("draft.stay")}
          </Button>
          <Button variant="destructive" size="sm" onClick={onLeave}>
            {t("draft.leave")}
          </Button>
        </div>
      </DialogContent>
    </Dialog>
  )
}
