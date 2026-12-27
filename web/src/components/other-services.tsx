import { Collapsible, CollapsibleTrigger } from "@zeabur-oss/design-system/components/collapsible"
import { listRowLinkVariants } from "@zeabur-oss/design-system/variants/list-row"
import {
  Table,
  TableHeader,
  TableHead,
  TableBody,
  TableRow,
  TableCell,
} from "@zeabur-oss/design-system/components/table"
import { Card } from "@zeabur-oss/design-system/components/card"
import { useId, useState } from "react"
import { Link } from "@tanstack/react-router"
import CaretRightIcon from "~icons/ph/caret-right"

import type { Schemas } from "@/api/client"
import { NothingFound } from "@/components/empty-page"
import { FilterField } from "@/components/filter-field"
import { Amount, Tile, useProjectsUsage, type Usage } from "@/components/project-card"

import { useT } from "@/i18n"
import { otherNamespaces } from "@/model/project"
import { Label } from "@zeabur-oss/design-system/components/label"
import { Section } from "@zeabur-oss/design-system/components/section"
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
    <div id="other-services" className="scroll-mt-6">
      <Section
        id="projects-other"
        title={t("projects.other")}
        note={t("projects.otherAbout")}
        action={
          <span className="flex items-center gap-2">
            <Switch id={switchId} checked={system} onCheckedChange={setSystem} />
            <Label htmlFor={switchId}>{t("projects.showSystem")}</Label>
          </span>
        }
      >
        {others.length === 0 ? (
          <p className="type-body text-secondary">{t("projects.noOther")}</p>
        ) : (
          <Namespaces namespaces={others} />
        )}
      </Section>
    </div>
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
        <Card>
          <Table aria-label={t("projects.other")}>
            <TableHeader>
              <TableRow>
                <TableHead className="w-full">{t("projects.columnName")}</TableHead>
                {usage ? (
                  <>
                    <TableHead className="text-right">{t("cluster.cpu")}</TableHead>
                    <TableHead className="text-right">{t("cluster.memory")}</TableHead>
                  </>
                ) : null}
                <TableHead />
              </TableRow>
            </TableHeader>
            <TableBody>
              {shown.map((p) => (
                <Row key={p.name} namespace={p} usage={usage} />
              ))}
            </TableBody>
          </Table>
          {matching.length > SHOWN ? (
            <Collapsible open={all} onOpenChange={setAll}>
              <CollapsibleTrigger variant="row">
                {all ? t("cluster.fewer") : t("cluster.more", matching.length - SHOWN)}
              </CollapsibleTrigger>
            </Collapsible>
          ) : null}
        </Card>
      )}
    </div>
  )
}

function Row({ namespace, usage }: { namespace: Schemas.ProjectSummary; usage?: Usage }) {
  const t = useT()
  return (
    <TableRow className="relative">
      <TableCell className="max-w-0">
        <Link
          data-slot="row-link"
          className={listRowLinkVariants()}
          to="/projects/$project"
          params={{ project: namespace.name }}
        >
          <span className="flex min-w-0 items-center gap-3">
            <Tile project={namespace} />
            <span className="min-w-0 truncate font-medium" translate="no" title={namespace.name}>
              {namespace.name}
            </span>
          </span>
        </Link>
      </TableCell>
      {usage
        ? (["cpu", "memory"] as const).map((resource) => (
            <TableCell key={resource}>
              <span className="block text-right tabular-nums">
                <span className="sr-only">{t(`cluster.${resource}`)} </span>
                <Amount project={namespace} resource={resource} usage={usage} />
              </span>
            </TableCell>
          ))
        : null}
      <TableCell>
        <CaretRightIcon className="size-4 justify-self-end text-tertiary" aria-hidden="true" />
      </TableCell>
    </TableRow>
  )
}
