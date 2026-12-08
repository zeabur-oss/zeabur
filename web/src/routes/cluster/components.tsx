import { useQuery } from "@tanstack/react-query"
import { type ReactNode, useState } from "react"
import ArchiveIcon from "~icons/ph/archive"
import ArrowSquareOutIcon from "~icons/ph/arrow-square-out"
import ArrowUpIcon from "~icons/ph/arrow-up"
import ArrowsClockwiseIcon from "~icons/ph/arrows-clockwise"
import CertificateIcon from "~icons/ph/certificate"
import ChartLineIcon from "~icons/ph/chart-line"
import ClockCounterClockwiseIcon from "~icons/ph/clock-counter-clockwise"
import CloudArrowUpIcon from "~icons/ph/cloud-arrow-up"
import DatabaseIcon from "~icons/ph/database"
import DownloadSimpleIcon from "~icons/ph/download-simple"
import GaugeIcon from "~icons/ph/gauge"
import GlobeIcon from "~icons/ph/globe"
import HardDriveIcon from "~icons/ph/hard-drive"
import HardDrivesIcon from "~icons/ph/hard-drives"
import HeartbeatIcon from "~icons/ph/heartbeat"
import LightningIcon from "~icons/ph/lightning"
import MagnifyingGlassIcon from "~icons/ph/magnifying-glass"
import PackageIcon from "~icons/ph/package"
import PulseIcon from "~icons/ph/pulse"
import ShieldCheckIcon from "~icons/ph/shield-check"
import SignpostIcon from "~icons/ph/signpost"
import SlidersHorizontalIcon from "~icons/ph/sliders-horizontal"
import TextAlignLeftIcon from "~icons/ph/text-align-left"

import { isStatus, type Schemas } from "@/api/client"
import { capabilitiesQuery, catalogQuery, clusterIncidentsQuery } from "@/api/queries"
import { useCapabilityLabel } from "@/components/capabilities"
import { useOpenComponent } from "@/components/component-installs"
import { Segmented } from "@/components/bits"
import { Problem } from "@/components/problem"
import { StatusPill } from "@/components/status"
import { Button } from "@zeabur-oss/design-system/components/button"
import { Skeleton } from "@zeabur-oss/design-system/components/skeleton"
import { Alert, AlertDescription, AlertTitle } from "@zeabur-oss/design-system/components/alert"
import { Tooltip } from "@zeabur-oss/design-system/components/tooltip"
import { type Locale, useI18n, useT } from "@/i18n"
import type { Icon } from "@/lib/icon"
import { docsUrl } from "@/lib/docs"
import { formatAgo } from "@/lib/format"
import { useQuantityFormat } from "@/lib/quantity"
import { buttonOf } from "@/model/component-button"
import { type Need, needOf, rankOf, updateOf } from "@/model/component-state"
import { Forbidden } from "@/routes/cluster/forbidden"
import { ClusterFrame } from "@/routes/cluster/frame"
import { OtherReleases } from "@/routes/cluster/other-releases"

const categories: {
  key: "traffic" | "observability" | "scaling" | "security" | "data" | "operations"
  names: string[]
}[] = [
  { key: "traffic", names: ["ingress", "certificates", "dns"] },
  {
    key: "observability",
    names: ["metrics", "logs", "observability-operator", "uptime-probes"],
  },
  { key: "scaling", names: ["event-autoscaling", "resource-recommendations"] },
  {
    key: "security",
    names: ["intrusion-prevention", "runtime-security", "vulnerability-scanning"],
  },
  {
    key: "data",
    names: ["databases", "postgres", "object-storage", "replicated-storage"],
  },
  {
    key: "operations",
    names: ["node-updates", "volume-backup", "builds", "image-updates"],
  },
]

const icons: Record<string, Icon> = {
  ingress: SignpostIcon,
  certificates: CertificateIcon,
  dns: GlobeIcon,
  metrics: ChartLineIcon,
  logs: TextAlignLeftIcon,
  "observability-operator": PulseIcon,
  "uptime-probes": HeartbeatIcon,
  "event-autoscaling": LightningIcon,
  "resource-recommendations": GaugeIcon,
  "intrusion-prevention": ShieldCheckIcon,
  "runtime-security": ShieldCheckIcon,
  "vulnerability-scanning": MagnifyingGlassIcon,
  "node-updates": CloudArrowUpIcon,
  "volume-backup": ClockCounterClockwiseIcon,
  databases: DatabaseIcon,
  postgres: DatabaseIcon,
  "replicated-storage": HardDriveIcon,
  "object-storage": ArchiveIcon,
  builds: PackageIcon,
  "image-updates": ArrowsClockwiseIcon,
}

type Filter = "all" | "installed" | "attention"

const NO_CAPABILITIES: Pick<Schemas.CapabilityList, "items" | "installed"> = {
  items: [],
  installed: 0,
}

/** One card: a component of a capability, what is installed of it, and what it needs. */
type Entry = {
  capability: Schemas.Capability
  component: Schemas.Component
  installation: Schemas.Installation | undefined
  need: Need | undefined
}

const inFilter = (entry: Entry, filter: Filter) =>
  filter === "all" ||
  (filter === "installed" ? entry.installation !== undefined : entry.need !== undefined)

/** Every component of every capability, with what is installed of it and what it needs. */
const entriesOf = (
  list: Schemas.Capability[],
  isDown: (capability: string, component: string) => boolean,
) =>
  list.flatMap((capability) =>
    capability.components.map((component): Entry => {
      const installation = installationOf(capability, component)
      const down = installation !== undefined && isDown(capability.name, component.id)
      return { capability, component, installation, need: needOf(installation, down) }
    }),
  )

const searchText = (entry: Entry, capLabel: (name: string) => string, locale: Locale) =>
  `${entry.capability.name} ${capLabel(entry.capability.name)} ${entry.component.displayName} ${summaryOf(entry.component, locale)}`.toLowerCase()

const known = new Set(categories.flatMap((c) => c.names))

/** Cards by category, the ones that need something first. */
const groupsOf = (entries: Entry[]) =>
  [
    ...categories.map((cat) => ({
      key: cat.key as string,
      items: entries.filter((e) => cat.names.includes(e.capability.name)),
    })),
    { key: "other", items: entries.filter((e) => !known.has(e.capability.name)) },
  ]
    .map((g) => ({ key: g.key, items: g.items.sort((a, b) => rankOf(a.need) - rankOf(b.need)) }))
    .filter((g) => g.items.length > 0)

export function ComponentsPage() {
  const { t, locale } = useI18n()
  const capLabel = useCapabilityLabel()
  const capabilities = useQuery(capabilitiesQuery)
  const [filter, setFilter] = useState<Filter>("all")
  const [query, setQuery] = useState("")
  const isDown = useDown()

  if (capabilities.isError && isStatus(capabilities.error, 403))
    return (
      <ClusterFrame tab="components">
        <Forbidden
          error={capabilities.error}
          what={t("cluster.whatComponents")}
          role="components"
        />
      </ClusterFrame>
    )

  const { items: list } = capabilities.data ?? NO_CAPABILITIES
  const entries = entriesOf(list, isDown)
  const keep = (entry: Entry) =>
    inFilter(entry, filter) &&
    (!query || searchText(entry, capLabel, locale).includes(query.toLowerCase()))
  const groups = groupsOf(entries.filter(keep))
  const counts = {
    all: entries.length,
    installed: entries.filter((e) => e.installation).length,
    attention: entries.filter((e) => e.need).length,
  }

  return (
    <ClusterFrame tab="components">
      <CatalogStatus />

      <section aria-labelledby="components-catalogue" className="flex flex-col gap-4">
        <h2 id="components-catalogue" className="type-heading">
          {t("cluster.catalogue")}
        </h2>
        <Attention entries={entries} onShow={() => setFilter("attention")} />
        <div className="flex flex-wrap items-center gap-2">
          <Segmented
            label={t("settings.filter")}
            value={filter}
            onChange={setFilter}
            options={(
              [
                ["all", t("common.all"), counts.all],
                ["installed", t("settings.installed"), counts.installed],
                ["attention", t("components.needsAttention"), counts.attention],
              ] as const
            ).map(([value, label, count]) => ({
              value,
              label: (
                <>
                  {label}
                  <span className="font-normal text-muted-foreground tabular-nums">{count}</span>
                </>
              ),
            }))}
          />
          <label className="ml-auto flex h-8 w-full items-center gap-2 rounded-lg border bg-background px-2.5 sm:w-64">
            <MagnifyingGlassIcon className="size-4 text-muted-foreground" aria-hidden="true" />
            <input
              value={query}
              onChange={(event) => setQuery(event.target.value)}
              aria-label={t("settings.searchComponents")}
              placeholder={t("settings.searchComponents")}
              className="w-full bg-transparent text-sm outline-none placeholder:text-muted-foreground"
            />
          </label>
        </div>

        <CatalogBody
          pending={capabilities.isPending}
          error={capabilities.isError ? capabilities.error : undefined}
          groups={groups}
          filter={filter}
        />
      </section>

      <OtherReleases releases={capabilities.data?.otherHelmReleases ?? []} />
    </ClusterFrame>
  )
}

function CatalogBody({
  pending,
  error,
  groups,
  filter,
}: {
  pending: boolean
  error: unknown
  groups: ReturnType<typeof groupsOf>
  filter: Filter
}) {
  const { t } = useI18n()
  if (pending)
    return (
      <div className="grid grid-cols-1 gap-3 md:grid-cols-2 xl:grid-cols-3">
        {Array.from({ length: 6 }, (_, i) => (
          <Skeleton key={i} variant="card" className="h-44" />
        ))}
      </div>
    )
  if (error) return <Problem error={error} />
  if (groups.length === 0)
    return (
      <p className="max-w-prose text-muted-foreground">
        {t(filter === "attention" ? "components.nothingNeeded" : "cluster.noComponents")}
      </p>
    )
  return groups.map((group) => (
    <section key={group.key} className="mt-2 flex flex-col gap-3">
      <h2 className="type-meta font-medium text-muted-foreground">
        {t(`category.${group.key as "traffic"}`)}
      </h2>
      <ul className="grid grid-cols-1 gap-3 md:grid-cols-2 xl:grid-cols-3">
        {group.items.map((entry) => (
          <li key={entry.component.id} className="flex">
            <ComponentCard entry={entry} />
          </li>
        ))}
      </ul>
    </section>
  ))
}

/** What the component gives the cluster, in the catalogue's words for `locale`. */
const summaryOf = (component: Schemas.Component, locale: Locale) =>
  component.summary[locale] ?? component.summary.en

/** This component itself, not another of its capability: metrics-server covers "metrics" without
 * VictoriaMetrics being installed. */
const installationOf = (capability: Schemas.Capability, component: Schemas.Component) =>
  capability.installations.find((i) => i.component === component.id)

/** Installed only once Zeabur has started every step; unsupported when no component of a missing
 * capability runs here. */
function stateOf({ installation, capability, need }: Entry) {
  if (need === "down") return "down"
  if (installation?.unstarted?.length) return "incomplete"
  if (need === "apply") return "changed"
  if (need) return need
  if (installation) return "installed"
  return capability.existing || capability.install ? undefined : "unsupported"
}

/** The installed components an incident says are down, by capability or component id: the
 * catalogue's names, as the incident gives them. */
function useDown() {
  const incidents = useQuery(clusterIncidentsQuery).data?.items ?? []
  const down = new Set(
    incidents
      .filter((i) => i.kind === "componentDown" && i.fault.component)
      .flatMap((i) => (i.fault.component ? [i.fault.component] : [])),
  )
  return (capability: string, component: string) => down.has(capability) || down.has(component)
}

/** Which Zeabur Catalog release the page shows, and why Zeabur could not read a newer one. */
function CatalogStatus() {
  const { t, locale } = useI18n()
  const query = useQuery(catalogQuery)
  const catalog = query.data
  if (!catalog) return null
  if (!catalog.version)
    return (
      <Alert variant="warn">
        <AlertTitle>{t("components.catalogUnreachable")}</AlertTitle>
        <AlertDescription>
          <p>{t("components.catalogUnaffected")}</p>
          <p className="font-mono break-all" translate="no">
            {catalog.url}
            {catalog.error ? `: ${catalog.error}` : ""}
          </p>
          <p>{t("components.catalogMirror")}</p>
          <Button
            variant="outline"
            size="xs"
            loading={query.isFetching}
            onClick={() => void query.refetch()}
          >
            {t("common.retry")}
          </Button>
        </AlertDescription>
      </Alert>
    )
  return (
    <p className="type-meta text-muted-foreground">
      {t(
        "components.catalog",
        catalog.version,
        catalog.fetchedAt ? formatAgo(catalog.fetchedAt, locale) : "",
      )}
      {catalog.error ? `${t("common.sep")}${t("components.catalogKept", catalog.error)}` : ""}
      {catalog.cacheError
        ? `${t("common.sep")}${t("components.catalogInMemory", catalog.cacheError)}`
        : ""}
    </p>
  )
}

function ComponentCard({ entry }: { entry: Entry }) {
  const { t, locale } = useI18n()
  const capLabel = useCapabilityLabel()
  const { capability, component, installation, need } = entry
  const CapIcon = icons[capability.name] ?? HardDrivesIcon
  return (
    <article className="flex w-full flex-col gap-3 rounded-xl border border-v2-border bg-card p-4 transition-colors hover:border-foreground/20">
      <div className="flex items-start gap-3">
        <span className="flex size-6 shrink-0 items-center justify-center text-muted-foreground">
          <CapIcon className="size-5" aria-hidden="true" />
        </span>
        <div className="flex min-w-0 flex-1 flex-col">
          <h3 className="truncate font-semibold">{component.displayName}</h3>
          <span className="text-xs text-muted-foreground">{capLabel(capability.name)}</span>
        </div>
        <StateChip state={stateOf(entry)} evidence={capability.evidence} />
      </div>
      {installation ? <InstalledVersion installation={installation} /> : null}
      <p className="line-clamp-3 type-body leading-normal text-muted-foreground">
        {summaryOf(component, locale)}
      </p>
      <MemoryNote memory={component.memory} />
      <UnstartedNote installation={installation} />
      {installation?.packagedChart ? (
        <PackagedNote by={t(sourceKey[installation.source])} chart={installation.packagedChart} />
      ) : null}
      {installation?.source === "zeabur" ? <ValuesNote /> : null}
      {installation ? null : <UnsupportedNote why={component.unsupported} />}
      <div className="mt-auto flex min-h-8 flex-wrap items-center gap-x-2 gap-y-1 pt-1">
        <span className="type-meta text-muted-foreground" translate="no">
          {component.license}
        </span>
        <a
          href={component.homepage}
          target="_blank"
          rel="noreferrer noopener"
          className="inline-flex shrink-0 items-center gap-1 text-xs text-muted-foreground hover:text-foreground"
        >
          {t("settings.homepage")}
          <ArrowSquareOutIcon className="size-3" aria-hidden="true" />
          <span className="sr-only">{t("settings.opensInNewTab")}</span>
        </a>
        <CardAction
          id={component.id}
          button={buttonOf(installation)}
          label={<ActionLabel entry={entry} />}
          need={need}
        />
      </div>
    </article>
  )
}

/** The memory Zeabur Catalog measured for the component, with one unit of its heaviest work. */
function MemoryNote({ memory }: { memory: Schemas.Component["memory"] }) {
  const t = useT()
  const format = useQuantityFormat()
  if (!memory) return null
  const total = format.memory(memory.totalBytes)
  const idle = format.memory(memory.idle.memoryBytes)
  const text = !memory.work
    ? t("components.memoryIdle", idle)
    : memory.work.name === "build"
      ? t("components.memoryBuild", total, idle)
      : memory.work.name === "load"
        ? t("components.memoryLoad", total, idle)
        : t("components.memoryWork", total, idle)
  return <p className="type-meta text-muted-foreground">{text}</p>
}

/** The steps Zeabur has not started, or else that its own objects are out of date. */
function UnstartedNote({ installation }: { installation: Schemas.Installation | undefined }) {
  const t = useT()
  if (installation?.unstarted?.length)
    return (
      <p className="type-meta text-warn-strong">
        {t("components.unstarted", t("common.list", installation.unstarted))}
      </p>
    )
  if (installation?.outdated)
    return <p className="type-meta text-warn-strong">{t("components.outdatedNote")}</p>
  return null
}

/** Where the values of a component Zeabur installed change, so a person or an AI agent does not
 * edit its HelmChart, which Zeabur writes again. */
function ValuesNote() {
  const { t, locale } = useI18n()
  return (
    <p className="type-meta text-muted-foreground">
      {t("components.valuesWhere")}{" "}
      <a
        href={docsUrl(locale, "cluster/components", t("components.valuesAnchor"))}
        target="_blank"
        rel="noreferrer noopener"
        className="inline-flex items-center gap-1 underline underline-offset-2 hover:text-foreground"
      >
        {t("components.valuesHow")}
        <ArrowSquareOutIcon className="size-3" aria-hidden="true" />
        <span className="sr-only">{t("settings.opensInNewTab")}</span>
      </a>
    </p>
  )
}

/** A component K3s or RKE2 deployed as a chart: its values change through a HelmChartConfig. */
function PackagedNote({ by, chart }: { by: string; chart: string }) {
  const { t, locale } = useI18n()
  return (
    <p className="type-meta text-muted-foreground">
      {t("components.packaged", by, chart)}{" "}
      <a
        href={docsUrl(locale, "cluster/components", t("components.packagedAnchor"))}
        target="_blank"
        rel="noreferrer noopener"
        className="inline-flex items-center gap-1 underline underline-offset-2 hover:text-foreground"
      >
        {t("components.packagedHow")}
        <ArrowSquareOutIcon className="size-3" aria-hidden="true" />
        <span className="sr-only">{t("settings.opensInNewTab")}</span>
      </a>
    </p>
  )
}

/** Opens the component's plan. A component Zeabur cannot install yet opens the same dialog, which
 * says how to install it another way. */
function CardAction({
  id,
  button,
  label,
  need,
}: {
  id: string
  button: "install" | "manage" | undefined
  label: ReactNode
  need: Need | undefined
}) {
  const open = useOpenComponent()
  const catalog = useQuery(catalogQuery).data
  const offline = catalog !== undefined && !catalog.version
  if (!button) return null
  return (
    <Button
      variant={button === "manage" && !need ? "ghost" : "outline"}
      size="xs"
      disabled={offline}
      onClick={() => open(id)}
      className="ml-auto"
    >
      {label}
    </Button>
  )
}

function StateChip({ state, evidence }: { state: string | undefined; evidence: string[] }) {
  const t = useT()
  if (state === "down")
    return (
      <StatusPill health="fail" size="sm" className="shrink-0">
        {t("status.failing")}
      </StatusPill>
    )
  if (state === "incomplete" || state === "changed" || state === "update")
    return (
      <StatusPill health="warn" size="sm" className="shrink-0">
        {t(chipKey[state])}
      </StatusPill>
    )
  if (state === "installed")
    return (
      <Tooltip
        content={
          <ul className="flex flex-col gap-0.5">
            {evidence.map((line) => (
              <li key={line} className="font-mono">
                {line}
              </li>
            ))}
          </ul>
        }
      >
        <span className="flex shrink-0 cursor-help">
          <StatusPill health="ok" size="sm">
            {t("settings.installed")}
          </StatusPill>
        </span>
      </Tooltip>
    )
  if (state === "unsupported")
    return (
      <span className="shrink-0 type-meta text-muted-foreground">{t("settings.unsupported")}</span>
    )
  return null
}

const chipKey = {
  incomplete: "components.incomplete",
  changed: "components.changed",
  update: "components.updateAvailable",
} as const

/** The installed version, the tested one it updates to, and what installed it. */
function InstalledVersion({ installation }: { installation: Schemas.Installation }) {
  const t = useT()
  const update = updateOf(installation)
  const by = installation.managedBy
    ? t("common.managedBy", installation.managedBy)
    : installation.source === "other"
      ? undefined
      : t(sourceKey[installation.source])
  return (
    <p className="flex flex-wrap items-center gap-x-2 gap-y-1 type-meta text-muted-foreground">
      {installation.version ? (
        <span className="type-mono text-foreground" translate="no">
          {installation.version}
          {update ? ` → ${update}` : ""}
        </span>
      ) : null}
      {update && installation.upgrade === "behind-major" ? (
        <StatusPill health="idle" size="sm">
          {t("components.majorUpdate")}
        </StatusPill>
      ) : null}
      {installation.upgrade === "ahead" ? <span>{t("cluster.newerThanTested")}</span> : null}
      {by ? <span>{by}</span> : null}
    </p>
  )
}

/** The button's words: what clicking it does to this component. */
function ActionLabel({ entry }: { entry: Entry }) {
  const t = useT()
  const { installation, need, component } = entry
  if (!installation) return <InstallLabel unsupported={Boolean(component.unsupported)} />
  const update = updateOf(installation)
  if (need === "update" && update)
    return (
      <>
        <ArrowUpIcon aria-hidden="true" data-icon="inline-start" />
        {t("components.updateTo", update)}
      </>
    )
  if (need === "apply") return t("components.applyChanges")
  return (
    <>
      <SlidersHorizontalIcon aria-hidden="true" data-icon="inline-start" />
      {t("components.manage")}
    </>
  )
}

/** How many installed components need a person, with a button that lists only them. */
function Attention({ entries, onShow }: { entries: Entry[]; onShow: () => void }) {
  const t = useT()
  const count = (need: Need) => entries.filter((e) => e.need === need).length
  const parts = [
    [count("update"), "components.attention.update"],
    [count("apply"), "components.attention.apply"],
    [count("down"), "components.attention.down"],
  ] as const
  const shown = parts.filter(([n]) => n > 0).map(([n, key]) => t(key, n))
  if (shown.length === 0) return null
  return (
    <div className="flex flex-wrap items-center gap-x-3 gap-y-1 rounded-lg border border-warn/30 bg-warn-soft/40 px-3 py-2 text-sm">
      <span>{t("common.list", shown)}</span>
      <Button variant="outline" size="xs" onClick={onShow}>
        {t("components.attention.show")}
      </Button>
    </div>
  )
}

/** Why Zeabur cannot install a component yet, on its card. */
function UnsupportedNote({ why }: { why: Schemas.Component["unsupported"] }) {
  const t = useT()
  if (!why) return null
  return (
    <p className="type-meta text-pretty text-muted-foreground">
      {t(`components.unsupported.${why}`)}
    </p>
  )
}

function InstallLabel({ unsupported }: { unsupported: boolean }) {
  const t = useT()
  if (unsupported) return t("components.howToInstall")
  return (
    <>
      <DownloadSimpleIcon aria-hidden="true" data-icon="inline-start" />
      {t("settings.installCommand")}
    </>
  )
}

const sourceKey = {
  k3s: "cluster.sourceK3s",
  rke2: "cluster.sourceRke2",
  zeabur: "cluster.sourceZeabur",
  "helm-chart": "cluster.sourceHelmChart",
  helm: "cluster.sourceHelm",
  other: "cluster.sourceOther",
} as const
