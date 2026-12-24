// The components of the cluster: what the installed ones do and how they are, then the ones that
// can be installed, by purpose.
import { useQuery } from "@tanstack/react-query"
import { getRouteApi } from "@tanstack/react-router"
import type { ReactNode } from "react"
import CaretRightIcon from "~icons/ph/caret-right"

import { isStatus } from "@/api/client"
import { catalogQuery } from "@/api/queries"
import { partNames, useComponentEntries } from "@/components/component-entries"
import { useOpenComponent } from "@/components/component-installs"
import { useComponentLoss, useComponentTitle } from "@/components/component-names"
import { LogsLink } from "@/components/component-notices"
import { FilterField } from "@/components/filter-field"
import { LoadingRows } from "@/components/page"
import { Problem } from "@/components/problem"
import { ColumnNames, Entry, Sheet } from "@/components/section"
import { StatusDot } from "@/components/status"
import { type Locale, useI18n, useT } from "@/i18n"
import { formatAgo } from "@/lib/format"
import { useQuantityFormat } from "@/lib/quantity"
import {
  type ComponentEntry,
  type ComponentWord,
  idleMemory,
  installableOf,
  installedOf,
  notHere,
} from "@/model/component-list"
import { Forbidden } from "@/routes/cluster/forbidden"
import { ClusterFrame } from "@/routes/cluster/frame"
import { Section } from "@/routes/cluster/section"
import { Button } from "@zeabur-oss/design-system/components/button"
import {
  Empty,
  EmptyContent,
  EmptyHeader,
  EmptyTitle,
} from "@zeabur-oss/design-system/components/empty"

const route = getRouteApi("/cluster/components")

/** What a person does next about an installed component, by its state. */
const nextStep: Partial<
  Record<
    ComponentWord,
    "components.why" | "components.continue" | "components.applyChanges" | "components.update"
  >
> = {
  installFailed: "components.why",
  removeFailed: "components.why",
  incomplete: "components.continue",
  changed: "components.applyChanges",
  update: "components.update",
}

type Installed = ReturnType<typeof installedOf>[number]

export function ComponentsPage() {
  const t = useT()
  const { entries, error, unread } = useComponentEntries()
  if (error && isStatus(error, 403))
    return (
      <ClusterFrame tab="components">
        <Forbidden error={error} what={t("cluster.whatComponents")} role="components" />
      </ClusterFrame>
    )
  return (
    <ClusterFrame tab="components">
      {entries ? (
        <Components entries={entries} unread={unread} />
      ) : error ? (
        <Problem error={error} />
      ) : (
        <LoadingRows label={t("common.loading")} rows={6} />
      )}
    </ClusterFrame>
  )
}

function Components({ entries, unread }: { entries: ComponentEntry[]; unread: boolean }) {
  const { t, locale } = useI18n()
  const titleOf = useComponentTitle()
  const { q = "" } = route.useSearch()
  const navigate = route.useNavigate()
  const search = (value: string) =>
    void navigate({ search: { q: value || undefined }, replace: true })
  const needle = q.trim().toLowerCase()
  const matches = (entry: ComponentEntry) =>
    textOf(entry, titleOf(entry.component), locale, partNames(entries, entry.component.id))
      .toLowerCase()
      .includes(needle)
  const installed = installedOf(entries).filter(matches)
  const groups = installableOf(entries.filter(matches))

  return (
    <>
      {entries.length > 0 ? (
        <FilterField value={q} onChange={search} label={t("components.search")} slash />
      ) : null}
      <InstalledSection
        entries={installed}
        memory={needle ? 0 : idleMemory(entries.filter((e) => e.installed?.installation))}
        unread={unread}
      />
      <Offline />
      <InstallableSection groups={groups} />
      {needle && installed.length === 0 && groups.length === 0 ? (
        <NoMatch onClear={() => search("")} />
      ) : null}
      <CatalogVersion />
    </>
  )
}

/** `memory`: the idle memory to show; none for 0. */
function InstalledSection({
  entries,
  memory,
  unread,
}: {
  entries: Installed[]
  memory: number
  unread: boolean
}) {
  const t = useT()
  const format = useQuantityFormat()
  if (entries.length === 0) return null
  return (
    <Section
      id="components-installed"
      title={t("settings.installed")}
      action={
        memory > 0 ? (
          <span className="type-meta text-secondary tabular-nums">
            {t("components.idleTotal", format.memory(memory))}
          </span>
        ) : undefined
      }
    >
      {unread ? <p className="type-meta text-secondary">{t("components.healthUnread")}</p> : null}
      <InstalledList entries={entries} />
    </Section>
  )
}

function InstallableSection({ groups }: { groups: ReturnType<typeof installableOf> }) {
  const t = useT()
  if (groups.length === 0) return null
  return (
    <Section
      id="components-available"
      title={t("components.can")}
      description={t("components.canWhy")}
    >
      <div className="gap-6 lg:columns-2">
        {groups.map(({ key, items }) => (
          <section
            key={key}
            aria-labelledby={`components-${key}`}
            className="mb-6 flex break-inside-avoid flex-col gap-3"
          >
            <h3 id={`components-${key}`} className="type-body font-medium text-main">
              {t(`components.group.${key}`)}
            </h3>
            <Sheet>
              <ul className="divide-y divide-v2-border">
                {items.map((entry) => (
                  <InstallableRow key={entry.component.id} entry={entry} />
                ))}
              </ul>
            </Sheet>
          </section>
        ))}
      </div>
    </Section>
  )
}

function NoMatch({ onClear }: { onClear: () => void }) {
  const t = useT()
  return (
    <Empty>
      <EmptyHeader>
        <EmptyTitle>{t("components.none")}</EmptyTitle>
      </EmptyHeader>
      <EmptyContent>
        <Button variant="outline" size="sm" onClick={onClear}>
          {t("components.clearSearch")}
        </Button>
      </EmptyContent>
    </Empty>
  )
}

const textOf = (
  { component, capability }: ComponentEntry,
  title: string,
  locale: Locale,
  parts: string[],
) =>
  [
    title,
    component.displayName,
    component.summary[locale] ?? component.summary.en,
    capability.name,
    ...parts,
  ].join(" ")

/** The name of a row, which opens the component's details from anywhere on the row. */
function RowTitle({ entry }: { entry: ComponentEntry }) {
  const title = useComponentTitle()(entry.component)
  const open = useOpenComponent()
  return (
    <button
      type="button"
      onClick={() => open(entry.component.id)}
      title={title}
      className="max-w-full truncate text-left text-sm font-medium text-main outline-none after:absolute after:inset-0 focus-visible:after:outline-2 focus-visible:after:-outline-offset-2 focus-visible:after:outline-ring"
    >
      {title}
    </button>
  )
}

function InstalledList({ entries }: { entries: Installed[] }) {
  const t = useT()
  return (
    <div className="@container">
      <Sheet>
        <ColumnNames className="hidden @3xl:grid @3xl:grid-cols-component">
          <span>{t("components.column.function")}</span>
          <span>{t("components.column.state")}</span>
          <span>{t("components.column.component")}</span>
          <span className="text-right">{t("components.column.memory")}</span>
          <span />
        </ColumnNames>
        <ul aria-label={t("settings.installed")} className="divide-y divide-v2-border">
          {entries.map((entry) => (
            <InstalledRow key={entry.component.id} entry={entry} />
          ))}
        </ul>
      </Sheet>
    </div>
  )
}

function InstalledRow({ entry }: { entry: Installed }) {
  const t = useT()
  const { memory } = useQuantityFormat()
  const lossOf = useComponentLoss()
  const { component, installed } = entry
  const word = t(`components.word.${installed.word}`)
  const loss = installed.word === "down" ? lossOf(component.id) : undefined
  const idle = component.memory?.idle.memoryBytes
  return (
    <li className="relative flex min-h-14 items-center gap-x-3 px-5 py-2.5 type-body hover:bg-v2-surface-hover @3xl:grid @3xl:grid-cols-component @3xl:gap-x-6">
      <StatusDot health={installed.health} className="@3xl:hidden" />
      <div className="flex min-w-0 flex-1 flex-col items-start gap-0.5">
        <RowTitle entry={entry} />
        <span className="max-w-full truncate type-meta text-secondary @3xl:hidden">
          {word}
          {t("common.sep")}
          <span translate="no">{component.displayName}</span>
        </span>
        {loss ? <span className="type-meta text-pretty text-secondary">{loss}</span> : null}
      </div>
      <span className="hidden items-center gap-2 text-main @3xl:flex">
        <StatusDot health={installed.health} />
        {word}
      </span>
      <span
        className="hidden truncate text-secondary @3xl:block"
        title={component.displayName}
        translate="no"
      >
        {component.displayName}
      </span>
      <span className="hidden text-right text-secondary tabular-nums @3xl:block">
        {idle === undefined ? "—" : memory(idle)}
      </span>
      <span className="relative z-1 flex shrink-0 items-center justify-end gap-2">
        <RowAction entry={entry} />
        <CaretRightIcon aria-hidden="true" className="size-3.5 text-secondary max-sm:hidden" />
      </span>
    </li>
  )
}

/** What to do next about an installed component; nothing when it needs no one. */
function RowAction({ entry: { component, installed } }: { entry: Installed }) {
  const t = useT()
  const install = useOpenComponent()
  if (installed.down) return <LogsLink workload={installed.down} />
  const label = nextStep[installed.word]
  if (!label) return null
  return (
    <Button variant="outline" size="sm" onClick={() => install(component.id)}>
      {t(label)}
    </Button>
  )
}

function InstallableRow({ entry }: { entry: ComponentEntry }) {
  const t = useT()
  const { memory } = useQuantityFormat()
  const install = useOpenComponent()
  const { component } = entry
  const away = notHere(entry)
  const idle = component.memory?.idle.memoryBytes
  const note: ReactNode = away
    ? t("components.notHere")
    : idle === undefined
      ? undefined
      : t("components.about", memory(idle))
  return (
    <li className="relative flex min-h-14 items-center gap-3 px-5 py-2.5 type-body hover:bg-v2-surface-hover">
      <div className="flex min-w-0 flex-1 flex-col items-start gap-0.5">
        <RowTitle entry={entry} />
        <span className="max-w-full truncate type-meta text-secondary">
          <span translate="no">{component.displayName}</span>
          {note ? t("common.sep") : null}
          {note}
        </span>
      </div>
      {away ? (
        <CaretRightIcon aria-hidden="true" className="size-3.5 shrink-0 text-secondary" />
      ) : (
        <Button
          variant="outline"
          size="sm"
          className="relative z-1"
          onClick={() => install(component.id)}
        >
          {t(component.unsupported ? "components.howToInstall" : "settings.installCommand")}
        </Button>
      )}
    </li>
  )
}

/** Zeabur has no copy of the catalog, so it cannot tell what is installed either. */
function Offline() {
  const t = useT()
  const catalog = useQuery(catalogQuery)
  if (!catalog.data || catalog.data.version) return null
  return (
    <Section id="components-available" title={t("components.can")}>
      <Sheet>
        <Entry
          health="warn"
          title={t("components.catalogUnreachable")}
          action={
            <Button
              variant="outline"
              size="sm"
              loading={catalog.isFetching}
              onClick={() => void catalog.refetch()}
            >
              {t("common.retry")}
            </Button>
          }
        >
          <p className="text-secondary">{t("components.catalogUnaffected")}</p>
          <p className="type-mono break-all text-secondary" translate="no">
            {catalog.data.url}
            {catalog.data.error ? `: ${catalog.data.error}` : ""}
          </p>
        </Entry>
      </Sheet>
    </Section>
  )
}

/** Which release of the catalog the page shows, and why Zeabur could not read a newer one. */
function CatalogVersion() {
  const { t, locale } = useI18n()
  const query = useQuery(catalogQuery)
  const catalog = query.data
  if (!catalog?.version) return null
  return (
    <div className="flex flex-wrap items-center gap-x-3 gap-y-1 type-meta text-secondary">
      <p>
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
      {catalog.error ? (
        <Button
          variant="outline"
          size="xs"
          loading={query.isFetching}
          onClick={() => void query.refetch()}
        >
          {t("common.retry")}
        </Button>
      ) : null}
    </div>
  )
}
