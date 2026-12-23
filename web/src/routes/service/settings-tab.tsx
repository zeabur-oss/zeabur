import { useLocation } from "@tanstack/react-router"
import { lazy, Suspense, useEffect, type ReactNode } from "react"

import { useQuery } from "@tanstack/react-query"

import type { Schemas } from "@/api/client"
import { buildsQuery } from "@/api/queries"
import { Part as PartOf, PartNav } from "@/components/part-nav"
import { LoadingRows } from "@/components/page"
import { cn } from "@/lib/utils"
import { useDraft } from "@/components/plan/draft"
import { refusedAmong, RefusedKinds } from "@/components/refused"
import { useT } from "@/i18n"
import { buildsOf } from "@/model/builds"
import { isTask, type Network, type Service } from "@/model/service"
import { refusedPlaces } from "@/routes/project/data"
import type { ServiceMode, SettingsPart } from "@/routes/search"
import { StorageTab } from "@/routes/service/storage"
import { ModeSwitch } from "@/routes/service/views"
import { YamlTab } from "@/routes/service/yaml"

const DisplayName = lazy(() =>
  import("@/routes/service/settings").then((m) => ({ default: m.DisplayNameSection })),
)
const Compute = lazy(() =>
  import("@/routes/service/settings").then((m) => ({
    default: m.ComputeSection,
  })),
)
const BuildSection = lazy(() =>
  import("@/routes/service/settings").then((m) => ({
    default: m.BuildSection,
  })),
)
const ImageSection = lazy(() =>
  import("@/routes/service/image-settings").then((m) => ({ default: m.ImageSection })),
)
const ImageUpdates = lazy(() =>
  import("@/routes/service/image-updates").then((m) => ({
    default: m.ImageUpdatesSection,
  })),
)
const Security = lazy(() =>
  import("@/routes/service/security").then((m) => ({
    default: m.SecuritySection,
  })),
)
const Tasks = lazy(() =>
  import("@/routes/service/tasks").then((m) => ({
    default: m.TasksSection,
  })),
)
const ScheduleSection = lazy(() =>
  import("@/routes/service/tasks").then((m) => ({
    default: m.ScheduleSection,
  })),
)
const HealthChecks = lazy(() =>
  import("@/routes/service/settings").then((m) => ({
    default: m.HealthChecksSection,
  })),
)

/** Display name, build, images, automatic updates, schedule, compute, health checks, storage, security and scheduled tasks, one under the other;
 * Images and build settings have their own review. */
export function SettingsTab({
  project,
  service,
  network,
  unreadable,
  mode,
  onMode,
}: {
  project: string
  service: Service
  network: Network
  unreadable: Schemas.Status[]
  mode?: ServiceMode
  onMode: (mode?: ServiceMode) => void
}) {
  const t = useT()
  const draft = useDraft()
  const hash = useLocation({ select: (l) => l.hash })
  const data = useQuery(buildsQuery(project)).data
  const builds = buildsOf(service, data?.builds)
  const parts = partsOf(service, builds.length > 0)

  useEffect(() => {
    if (!hash || mode) return
    document.getElementById(hash)?.scrollIntoView({ block: "start" })
  }, [hash, mode])

  return (
    <div className="flex flex-col gap-6">
      <ModeSwitch tab="settings" mode={mode} onMode={onMode}>
        {mode ? null : (
          <PartNav
            label={t("settings.sections")}
            parts={parts}
            name={(part) => t(`part.${part}`)}
            mark={(part) => (draft?.parts.includes(part) ? <PendingMark /> : null)}
          />
        )}
      </ModeSwitch>
      {mode === "yaml" ? <YamlTab project={project} service={service} /> : null}
      {/* Kept while the YAML shows, so edits typed here stay in the draft. */}
      <div key={draft?.generation} hidden={mode === "yaml"} className="flex min-w-0 flex-col gap-8">
        <Suspense fallback={<LoadingRows label={t("common.loading")} rows={4} />}>
          <Part id="display-name">
            <DisplayName key={service.displayName} project={project} service={service} />
          </Part>
          {parts.includes("build") ? (
            <Part id="build">
              <BuildSection
                project={project}
                service={service}
                builds={builds}
                keelWebhook={data?.keelWebhook ?? ""}
              />
            </Part>
          ) : null}
          {imageSections.map(([id, Section]) =>
            parts.includes(id) ? (
              <Part key={id} id={id}>
                <Section project={project} service={service} />
              </Part>
            ) : null,
          )}
          {parts.includes("schedule") ? (
            <Part id="schedule">
              <ScheduleSection project={project} service={service} />
            </Part>
          ) : null}
          <Part id="compute">
            <Compute project={project} service={service} />
          </Part>
          {parts.includes("health-checks") ? (
            <Part id="health-checks">
              <HealthChecks project={project} service={service} network={network} />
            </Part>
          ) : null}
          <Part id="storage">
            <div className="flex flex-col gap-4">
              <RefusedKinds errors={refusedAmong(unreadable, refusedPlaces.claims)} />
              <StorageTab project={project} service={service} />
            </div>
          </Part>
          {parts.includes("security") ? (
            <Part id="security">
              <Security project={project} service={service} />
            </Part>
          ) : null}
          {parts.includes("tasks") ? (
            <Part id="tasks">
              <Tasks project={project} service={service} />
            </Part>
          ) : null}
        </Suspense>
      </div>
    </div>
  )
}

const imageSections = [
  ["images", ImageSection, (service: Service) => service.kind !== "Job"],
  // Built services deploy through their Build settings.
  ["updates", ImageUpdates, (service: Service, built: boolean) => !built && service.imageUpdates],
] as const

function partsOf(service: Service, built: boolean): SettingsPart[] {
  const task = isTask(service.kind)
  // A long-running service without a Build may connect a repository there.
  return [
    "display-name",
    ...(built || !task ? (["build"] as const) : []),
    ...imageSections.filter(([, , visible]) => visible(service, built)).map(([id]) => id),
    ...(service.schedule ? (["schedule"] as const) : []),
    "compute",
    ...(task ? [] : (["health-checks"] as const)),
    "storage",
    // A Job's pod template can't change.
    ...(service.kind === "Job" ? [] : (["security"] as const)),
    ...(task ? [] : (["tasks"] as const)),
  ]
}

function Part({ id, children }: { id: SettingsPart; children: ReactNode }) {
  const t = useT()
  return (
    <PartOf id={id} label={t(`part.${id}`)}>
      {children}
    </PartOf>
  )
}

/** A pending edit's mark, beside a part's link or a tab. */
export function PendingMark({ className }: { className?: string }) {
  const t = useT()
  return (
    <span className={cn("flex items-center", className)}>
      <span aria-hidden="true" className="size-1.5 rounded-full bg-progress" />
      <span className="sr-only">{t("draft.pendingHere")}</span>
    </span>
  )
}
