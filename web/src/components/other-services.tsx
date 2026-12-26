import { useId, useState } from "react"
import { Link } from "@tanstack/react-router"
import CaretDownIcon from "~icons/ph/caret-down"
import CaretRightIcon from "~icons/ph/caret-right"

import type { Schemas } from "@/api/client"
import { NothingFound } from "@/components/empty-page"
import { FilterField } from "@/components/filter-field"
import { Amount, Tile, useProjectsUsage, type Usage } from "@/components/project-card"
import { ColumnNames, Sheet } from "@/components/section"
import { useT } from "@/i18n"
import { cn } from "@/lib/utils"
import { otherNamespaces } from "@/model/project"
import { Button } from "@zeabur-oss/design-system/components/button"
import { Label } from "@zeabur-oss/design-system/components/label"
import { SectionHeader } from "@zeabur-oss/design-system/components/section-header"
import { Switch } from "@zeabur-oss/design-system/components/switch"

/** Above this many namespaces the list gets a filter and a bound. */
const FILTER_AT = 10
const SHOWN = 20

/** The namespaces that are not projects. Each opens as a project does. */
export function OtherServices({ items }: { items: readonly Schemas.ProjectSummary[] }) {
  const t = useT()
  const [system, setSystem] = useState(false)
  const switchId = useId()
  const others = otherNamespaces(items, system)
  if (otherNamespaces(items, true).length === 0) return null
  return (
    <section id="other-services" aria-labelledby="projects-other" className="flex flex-col gap-3">
      <div className="flex flex-wrap items-end justify-between gap-x-6 gap-y-2">
        <SectionHeader
          id="projects-other"
          title={t("projects.other")}
          description={t("projects.otherAbout")}
        />
        <span className="flex items-center gap-2">
          <Switch id={switchId} checked={system} onCheckedChange={setSystem} />
          <Label htmlFor={switchId}>{t("projects.showSystem")}</Label>
        </span>
      </div>
      {others.length === 0 ? (
        <p className="type-body text-secondary">{t("projects.noOther")}</p>
      ) : (
        <Namespaces namespaces={others} />
      )}
    </section>
  )
}

function Namespaces({ namespaces }: { namespaces: Schemas.ProjectSummary[] }) {
  const t = useT()
  const [query, setQuery] = useState("")
  const [all, setAll] = useState(false)
  const { usage } = useProjectsUsage()
  const needle = query.trim().toLowerCase()
  const matching = namespaces.filter((p) => p.name.includes(needle))
  const shown = all ? matching : matching.slice(0, SHOWN)
  return (
    <div className="@container flex flex-col gap-3">
      {namespaces.length > FILTER_AT ? (
        <FilterField value={query} onChange={setQuery} label={t("projects.filterOther")} />
      ) : null}
      {matching.length === 0 ? (
        <NothingFound
          title={t("projects.noOtherMatch")}
          query={query}
          onClear={() => setQuery("")}
        />
      ) : (
        <Sheet>
          <ColumnNames className={cn("grid gap-x-2 px-4 @2xl:gap-x-6", columns(usage))}>
            <span>{t("projects.columnName")}</span>
            {usage ? (
              <>
                <span className="text-right">{t("cluster.cpu")}</span>
                <span className="text-right">{t("cluster.memory")}</span>
              </>
            ) : null}
            <span />
          </ColumnNames>
          <ul aria-label={t("projects.other")} className="divide-y divide-v2-border">
            {shown.map((p) => (
              <Row key={p.name} namespace={p} usage={usage} />
            ))}
          </ul>
        </Sheet>
      )}
      {matching.length > SHOWN ? (
        <div>
          <Button variant="ghost" size="sm" onClick={() => setAll(!all)} aria-expanded={all}>
            <CaretDownIcon aria-hidden="true" data-icon="inline-start" />
            {all ? t("cluster.fewer") : t("cluster.more", matching.length - SHOWN)}
          </Button>
        </div>
      ) : null}
    </div>
  )
}

const columns = (usage?: Usage) =>
  usage ? "grid-cols-other-phone @2xl:grid-cols-other" : "grid-cols-other-plain"

function Row({ namespace, usage }: { namespace: Schemas.ProjectSummary; usage?: Usage }) {
  const t = useT()
  return (
    <li>
      <Link
        to="/projects/$project"
        params={{ project: namespace.name }}
        className={cn(
          "grid min-h-13 items-center gap-x-2 px-4 py-2 type-body focus-inset hover:bg-v2-surface-hover @2xl:gap-x-6",
          columns(usage),
        )}
      >
        <span className="flex min-w-0 items-center gap-3">
          <Tile project={namespace} />
          <span className="min-w-0 truncate font-medium" translate="no" title={namespace.name}>
            {namespace.name}
          </span>
        </span>
        {usage
          ? (["cpu", "memory"] as const).map((resource) => (
              <span key={resource} className="text-right whitespace-nowrap tabular-nums">
                <span className="sr-only">{t(`cluster.${resource}`)} </span>
                <Amount project={namespace} resource={resource} usage={usage} />
              </span>
            ))
          : null}
        <CaretRightIcon className="size-4 justify-self-end text-tertiary" aria-hidden="true" />
      </Link>
    </li>
  )
}
