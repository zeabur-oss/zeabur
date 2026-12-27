// The components of the cluster under their names in Zeabur Catalog: the installed ones and how they
// are, then the ones that can be installed.
import {
  TableBody,
  TableCell,
  TableRow,
  TableHeader,
  TableHead,
  Table,
} from "@zeabur-oss/design-system/components/table"
import { ListRow } from "@zeabur-oss/design-system/components/list-row"
import { Card } from "@zeabur-oss/design-system/components/card"
import { Section } from "@zeabur-oss/design-system/components/section"
import { useQuery } from "@tanstack/react-query"
import { getRouteApi } from "@tanstack/react-router"
import CaretRightIcon from "~icons/ph/caret-right"

import { isStatus, type Schemas } from "@/api/client"
import { catalogQuery } from "@/api/queries"
import { useComponentEntries, useSummaryOf } from "@/components/component-entries"
import { useOpenComponent } from "@/components/component-installs"
import { LogsLink, NotReady } from "@/components/component-notices"
import { NothingFound } from "@/components/empty-page"
import { FilterField } from "@/components/filter-field"
import { LoadingRows } from "@/components/page"
import { Problem } from "@/components/problem"
import { StatusDot } from "@/components/status"
import { useI18n, useT } from "@/i18n"
import { formatAgo } from "@/lib/format"
import { useQuantityFormat } from "@/lib/quantity"
import { cn } from "@/lib/utils"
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
import { Button } from "@zeabur-oss/design-system/components/button"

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
        <Forbidden error={error} what={t("cluster.whatComponents")} role="components" page />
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
  const t = useT()
  const summaryOf = useSummaryOf()
  const { q = "" } = route.useSearch()
  const navigate = route.useNavigate()
  const search = (value: string) =>
    void navigate({ search: { q: value || undefined }, replace: true })
  const needle = q.trim().toLowerCase()
  const matches = ({ component }: ComponentEntry) =>
    [component.displayName, summaryOf(component), component.id].some((text) =>
      text.toLowerCase().includes(needle),
    )
  const installed = installedOf(entries).filter(matches)
  const installable = installableOf(entries).filter(matches)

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
      <InstallableSection entries={installable} />
      {needle && installed.length === 0 && installable.length === 0 ? (
        <NothingFound title={t("components.none")} query={q} onClear={() => search("")} />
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
    <div id="components-installed" className="scroll-mt-6">
      <Section
        id="components-installed-title"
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
    </div>
  )
}

function InstallableSection({ entries }: { entries: ComponentEntry[] }) {
  const t = useT()
  if (entries.length === 0) return null
  return (
    <div id="components-available" className="scroll-mt-6">
      <Section
        id="components-available-title"
        title={t("components.can")}
        note={t("components.canWhy")}
      >
        <div className="@container">
          <Card>
            <ul aria-label={t("components.can")}>
              {entries.map((entry) => (
                <InstallableRow key={entry.component.id} entry={entry} />
              ))}
            </ul>
          </Card>
        </div>
      </Section>
    </div>
  )
}

/** The name of a component, which opens its details from anywhere on the row, and what it is for. */
function Named({ component }: { component: Schemas.Component }) {
  const summaryOf = useSummaryOf()
  const open = useOpenComponent()
  return (
    <>
      <button
        type="button"
        onClick={() => open(component.id)}
        className="max-w-full text-left font-medium break-words text-main outline-none after:absolute after:inset-0 focus-visible:after:outline-2 focus-visible:after:-outline-offset-2 focus-visible:after:outline-ring"
        translate="no"
      >
        {component.displayName}
      </button>
      <span className="block type-meta font-normal text-pretty text-secondary">
        {summaryOf(component)}
      </span>
    </>
  )
}

function InstalledList({ entries }: { entries: Installed[] }) {
  const t = useT()
  return (
    <div className="@container">
      <Card>
        <Table aria-label={t("settings.installed")} className="table-fixed @max-3xl:block">
          <TableHeader className="@max-3xl:hidden">
            <TableRow>
              <TableHead className="w-2/5">{t("components.column.component")}</TableHead>
              <TableHead>{t("components.column.state")}</TableHead>
              <TableHead className="text-right">{t("components.column.memory")}</TableHead>
              <TableHead />
            </TableRow>
          </TableHeader>
          <TableBody className="@max-3xl:block">
            {entries.map((entry) => (
              <InstalledRow key={entry.component.id} entry={entry} />
            ))}
          </TableBody>
        </Table>
      </Card>
    </div>
  )
}

function InstalledRow({ entry }: { entry: Installed }) {
  const { memory } = useQuantityFormat()
  const { component, installed } = entry
  const idle = component.memory?.idle.memoryBytes
  return (
    <TableRow className="relative @max-3xl:flex @max-3xl:items-center">
      <TableCell className="min-w-0 whitespace-normal @max-3xl:flex-1">
        <div className="flex min-w-0 flex-1 flex-col items-start gap-0.5">
          <Named component={component} />
          <State installed={installed} className="type-meta @3xl:hidden" />
        </div>
      </TableCell>
      <TableCell className="whitespace-normal @max-3xl:hidden">
        <State installed={installed} />
      </TableCell>
      <TableCell className="text-right @max-3xl:hidden">
        <span className="text-secondary tabular-nums">
          {idle === undefined ? "—" : memory(idle)}
        </span>
      </TableCell>
      <TableCell>
        <span className="relative z-1 flex shrink-0 items-center justify-end gap-2">
          <RowAction entry={entry} />
          <CaretRightIcon aria-hidden="true" className="size-3.5 text-secondary max-sm:hidden" />
        </span>
      </TableCell>
    </TableRow>
  )
}

/** The state of a component, and the workload to blame when it is down. */
function State({
  installed: { word, health, down },
  className,
}: {
  installed: Installed["installed"]
  className?: string
}) {
  const t = useT()
  return (
    <div className={cn("flex min-w-0 gap-2", className)}>
      <StatusDot health={health} className="mt-1 @3xl:mt-1.5" />
      <span className="flex min-w-0 flex-col gap-0.5">
        <span className="text-main">{t(`components.word.${word}`)}</span>
        {down ? (
          <span className="type-meta text-secondary">
            <NotReady workload={down} />
          </span>
        ) : null}
      </span>
    </div>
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
    <Button variant="secondary" onClick={() => install(component.id)}>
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
  const note = away
    ? t("components.notHere")
    : idle === undefined
      ? undefined
      : t("components.about", memory(idle))
  return (
    <ListRow
      title={<Named component={component} />}
      meta={note}
      actions={
        away ? (
          <CaretRightIcon aria-hidden="true" className="size-3.5 shrink-0 text-secondary" />
        ) : (
          <Button
            variant="secondary"
            className="relative z-1"
            onClick={() => install(component.id)}
          >
            {t(component.unsupported ? "components.howToInstall" : "settings.installCommand")}
          </Button>
        )
      }
    />
  )
}

/** Zeabur has no copy of the catalog, so it cannot tell what is installed either. */
function Offline() {
  const t = useT()
  const catalog = useQuery(catalogQuery)
  if (!catalog.data || catalog.data.version) return null
  return (
    <div id="components-available" className="scroll-mt-6">
      <Section id="components-available-title" title={t("components.can")}>
        <Card>
          <ListRow
            as="div"
            leading={<StatusDot health="warn" />}
            title={t("components.catalogUnreachable")}
            actions={
              <Button
                variant="secondary"
                loading={catalog.isFetching}
                onClick={() => void catalog.refetch()}
              >
                {t("common.retry")}
              </Button>
            }
            description={
              <div className="flex min-w-0 flex-col gap-0.5">
                <p className="text-secondary">{t("components.catalogUnaffected")}</p>
                <p className="type-mono break-all text-secondary" translate="no">
                  {catalog.data.url}
                  {catalog.data.error ? `: ${catalog.data.error}` : ""}
                </p>
              </div>
            }
          />
        </Card>
      </Section>
    </div>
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
        <Button variant="secondary" loading={query.isFetching} onClick={() => void query.refetch()}>
          {t("common.retry")}
        </Button>
      ) : null}
    </div>
  )
}
