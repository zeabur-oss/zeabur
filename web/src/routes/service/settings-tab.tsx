import { useQuery } from "@tanstack/react-query"
import { useLocation } from "@tanstack/react-router"
import { lazy, Suspense, useEffect, type ReactNode } from "react"
import ArrowLeftIcon from "~icons/ph/arrow-left"

import type { Schemas } from "@/api/client"
import { buildsQuery } from "@/api/queries"
import { GateNote, useGate } from "@/components/gate"
import { LoadingRows } from "@/components/page"
import { useDraft } from "@/components/plan/draft"
import { refusedAmong, RefusedKinds } from "@/components/refused"
import {
  GatedSettings,
  ReadOnlySettings,
  SettingButton,
  SettingRow,
  SettingRows,
  SettingsGroup,
  useReadOnly,
} from "@/components/setting-rows"
import { useI18n, useT } from "@/i18n"
import { formatDate } from "@/lib/format"
import { cn } from "@/lib/utils"
import { buildsOf } from "@/model/builds"
import { isTask, type Network, type Service } from "@/model/service"
import { serviceSettingsSections } from "@/modules/service-settings"
import { refusedPlaces } from "@/routes/project/data"
import type { ServiceMode } from "@/routes/search"
import { YamlTab } from "@/routes/service/yaml"
import { Alert, AlertDescription, AlertTitle } from "@zeabur-oss/design-system/components/alert"
import { Button } from "@zeabur-oss/design-system/components/button"

// One chunk for the rows: a chunk of its own for each moves shared code onto the first page load.
const rows = () => import("@/routes/service/settings")
const BuildRows = lazy(() => rows().then((m) => ({ default: m.BuildRows })))
const ImageRows = lazy(() => rows().then((m) => ({ default: m.ImageRows })))
const ImageUpdateRows = lazy(() => rows().then((m) => ({ default: m.ImageUpdateRows })))
const ComputeRows = lazy(() => rows().then((m) => ({ default: m.ComputeRows })))
const HealthCheckRows = lazy(() => rows().then((m) => ({ default: m.HealthCheckRows })))
const StorageRows = lazy(() => rows().then((m) => ({ default: m.StorageRows })))
const StorageBackups = lazy(() => rows().then((m) => ({ default: m.StorageBackups })))
const ScheduleRow = lazy(() => rows().then((m) => ({ default: m.ScheduleRow })))
const TaskRows = lazy(() => rows().then((m) => ({ default: m.TaskRows })))
const SecurityRow = lazy(() => rows().then((m) => ({ default: m.SecurityRow })))
const DisplayNameRow = lazy(() => rows().then((m) => ({ default: m.DisplayNameRow })))

interface Props {
  project: string
  service: Service
  network: Network
  unreadable: Schemas.Status[]
  mode?: ServiceMode
  onMode: (mode?: ServiceMode) => void
  onDelete: () => void
}

/** Every setting of the service on one page, or its YAML. */
export function SettingsTab(props: Props) {
  const { project, service, mode, onMode } = props
  const t = useT()
  const draft = useDraft()
  const hash = useLocation({ select: (l) => l.hash })
  useEffect(() => {
    if (!hash || mode) return
    document.getElementById(hash)?.scrollIntoView({ block: "start" })
  }, [hash, mode])
  return (
    <>
      {mode === "yaml" ? (
        <div className="flex flex-col gap-4">
          <Button variant="ghost" size="sm" className="self-start" onClick={() => onMode()}>
            <ArrowLeftIcon aria-hidden="true" data-icon="inline-start" />
            {t("yaml.back")}
          </Button>
          <YamlTab project={project} service={service} />
        </div>
      ) : null}
      {/* Kept while the YAML shows, so edits typed here stay in the draft. */}
      <div key={draft?.generation} hidden={mode === "yaml"} className="flex min-w-0 flex-col gap-8">
        <Suspense fallback={<LoadingRows label={t("common.loading")} rows={4} />}>
          <Settings {...props} />
        </Suspense>
      </div>
    </>
  )
}

function Settings({ project, service, network, unreadable, onMode, onDelete }: Props) {
  const t = useT()
  const gate = useGate(project, "changeServices")
  const managed = service.provenance.tool ?? undefined
  const task = isTask(service.kind)
  return (
    <ReadOnlySettings value={!!managed || !gate.open}>
      {managed ? (
        <Alert variant="info">
          <AlertTitle>{t("ops.managedEdit", managed)}</AlertTitle>
          <AlertDescription>{t("common.managedByDetail", managed)}</AlertDescription>
        </Alert>
      ) : (
        <GateNote gate={gate} />
      )}
      <Source project={project} service={service} />
      <SettingsGroup title={t(task ? "settings.group.resources" : "settings.group.compute")}>
        <SettingRows id="compute">
          <ComputeRows project={project} service={service} />
        </SettingRows>
      </SettingsGroup>
      {task ? null : (
        <SettingsGroup title={t("form.health")}>
          <SettingRows id="health-checks">
            <HealthCheckRows project={project} service={service} network={network} />
          </SettingRows>
        </SettingsGroup>
      )}
      <SettingsGroup title={t("settings.group.storage")}>
        <SettingRows id="storage">
          <RefusedKinds errors={refusedAmong(unreadable, refusedPlaces.claims)} />
          <GatedSettings project={project} action="changeStorage">
            <StorageRows project={project} service={service} />
          </GatedSettings>
        </SettingRows>
        <Schedules project={project} service={service} />
      </SettingsGroup>
      <StorageBackups project={project} service={service} />
      <SettingsGroup title={t("settings.group.run")}>
        {/* A Job's pod template can't change. */}
        {service.kind === "Job" ? null : (
          <SettingRows id="security">
            {serviceSettingsSections
              .filter((s) => s.applies(service))
              .map(({ module, Section }) => (
                <Section key={module} project={project} service={service} />
              ))}
            <SecurityRow project={project} service={service} />
          </SettingRows>
        )}
        <YamlRow onOpen={() => onMode("yaml")} />
      </SettingsGroup>
      <NameAndDeletion service={service} onDelete={onDelete} />
    </ReadOnlySettings>
  )
}

/** Where the service's image comes from: its source and builds, the image and its registry, and
 * which new versions it takes on its own. */
function Source({ project, service }: { project: string; service: Service }) {
  const t = useT()
  const data = useQuery(buildsQuery(project)).data
  const builds = buildsOf(service, data?.builds)
  const built = builds.length > 0
  // A long-running service without a Build may connect a repository there.
  const build =
    built || !isTask(service.kind) ? (
      <SettingRows id="build">
        <BuildRows
          project={project}
          service={service}
          builds={builds}
          keelWebhook={data?.keelWebhook ?? ""}
        />
      </SettingRows>
    ) : null
  const job = service.kind === "Job"
  if (job && !build) return null
  return (
    <SettingsGroup title={t("settings.group.source")}>
      {built ? build : null}
      {job ? null : (
        <SettingRows id="images">
          <ImageRows project={project} service={service} />
        </SettingRows>
      )}
      {/* Built services deploy through their Build settings. */}
      {built ? null : <Unbuilt service={service}>{build}</Unbuilt>}
    </SettingsGroup>
  )
}

function Unbuilt({ service, children }: { service: Service; children: ReactNode }) {
  return (
    <>
      <SettingRows id="updates">
        <ImageUpdateRows service={service} />
      </SettingRows>
      {children}
    </>
  )
}

/** A CronJob's own schedule, or the tasks that run a service's image at set times. */
function Schedules({ project, service }: { project: string; service: Service }) {
  const gate = useGate(project, "changeServices")
  if (service.schedule)
    return (
      <SettingRows id="schedule">
        <ScheduleRow service={service} />
      </SettingRows>
    )
  if (isTask(service.kind)) return null
  return (
    // A task is a CronJob of its own, so it can be added to a service that another tool manages.
    <ReadOnlySettings value={!gate.open}>
      <SettingRows id="tasks">
        <TaskRows project={project} service={service} />
      </SettingRows>
    </ReadOnlySettings>
  )
}

function YamlRow({ onOpen }: { onOpen: () => void }) {
  const t = useT()
  return (
    <ReadOnlySettings value={false}>
      <SettingRow label="YAML" hint={t("yaml.rowHint")}>
        <SettingButton onClick={onOpen}>{t("yaml.open")}</SettingButton>
      </SettingRow>
    </ReadOnlySettings>
  )
}

function NameAndDeletion({ service, onDelete }: { service: Service; onDelete: () => void }) {
  const { t, locale } = useI18n()
  const readOnly = useReadOnly()
  return (
    <SettingsGroup title={t(readOnly ? "settings.group.name" : "settings.group.nameAndDelete")}>
      <SettingRows id="display-name">
        <DisplayNameRow key={service.displayName} service={service} />
      </SettingRows>
      {service.createdAt ? (
        <SettingRow label={t("settings.createdAt")}>
          <Shown>{formatDate(service.createdAt, locale)}</Shown>
        </SettingRow>
      ) : null}
      {readOnly ? null : (
        <SettingRow label={t("service.delete")} hint={t("settings.deleteHint")}>
          <Button variant="secondary-destructive" size="sm" onClick={onDelete}>
            {t("service.delete")}
          </Button>
        </SettingRow>
      )}
    </SettingsGroup>
  )
}

function Shown({ children }: { children: ReactNode }) {
  return <span className="type-body text-main">{children}</span>
}

/** A pending edit's mark on a tab. */
export function PendingMark({ className }: { className?: string }) {
  const t = useT()
  return (
    <span className={cn("flex items-center", className)}>
      <span aria-hidden="true" className="size-1.5 rounded-full bg-progress" />
      <span className="sr-only">{t("draft.pendingHere")}</span>
    </span>
  )
}
