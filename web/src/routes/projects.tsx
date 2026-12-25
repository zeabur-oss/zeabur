import { useQuery } from "@tanstack/react-query"
import { getRouteApi, Link, useNavigate } from "@tanstack/react-router"
import { useId, useState } from "react"
import CaretDownIcon from "~icons/ph/caret-down"
import CaretRightIcon from "~icons/ph/caret-right"

import { isStatus, toProblem, type Schemas } from "@/api/client"
import { projectsQuery } from "@/api/queries"
import { FilterField } from "@/components/filter-field"
import { AdoptMenu } from "@/components/adopt"
import { NewProjectButton } from "@/components/new-project"
import { Problem } from "@/components/problem"
import { ProjectCollection } from "@/components/project-card"
import { ProjectIcon } from "@/components/project-icon"
import { Sheet } from "@/components/section"
import { useT } from "@/i18n"
import { mayAdoptNone, otherNamespaces, projectRank, readable } from "@/model/project"
import {
  Collapsible,
  CollapsibleContent,
  CollapsibleTrigger,
} from "@zeabur-oss/design-system/components/collapsible"
import {
  Empty,
  EmptyDescription,
  EmptyHeader,
  EmptyMedia,
  EmptyTitle,
} from "@zeabur-oss/design-system/components/empty"
import { Button } from "@zeabur-oss/design-system/components/button"
import { Illustration } from "@zeabur-oss/design-system/components/illustration"
import { Label } from "@zeabur-oss/design-system/components/label"
import { PageHeader } from "@zeabur-oss/design-system/components/page-header"
import { Skeleton } from "@zeabur-oss/design-system/components/skeleton"
import { Switch } from "@zeabur-oss/design-system/components/switch"
import { PageColumn } from "@zeabur-oss/design-system/components/page-column"

const route = getRouteApi("/projects")

/** Above this many namespaces the list gets a filter and a bound. */
const FILTER_AT = 10
const NAMESPACES_SHOWN = 20

type Namespace = ReturnType<typeof otherNamespaces>[number]

/** Namespaces that are not projects yet, each with Adopt. Many get a filter and a bound; none
 * is a quiet line rather than an empty box. */
export function OtherNamespaces({
  namespaces,
  limit = NAMESPACES_SHOWN,
}: {
  namespaces: readonly Namespace[]
  limit?: number
}) {
  const t = useT()
  const [query, setQuery] = useState("")
  const [all, setAll] = useState(false)
  if (namespaces.length === 0)
    return <p className="type-meta text-muted-foreground">{t("projects.noOther")}</p>
  const needle = query.trim().toLowerCase()
  const matching = needle
    ? namespaces.filter((p) => p.name.toLowerCase().includes(needle))
    : namespaces
  const shown = all ? matching : matching.slice(0, limit)
  return (
    <div className="flex flex-col gap-3">
      {namespaces.length > FILTER_AT ? (
        <FilterField value={query} onChange={setQuery} label={t("projects.filterOther")} />
      ) : null}
      {matching.length === 0 ? (
        <p className="type-meta text-muted-foreground">
          {t("projects.noOtherMatch", query.trim())}
        </p>
      ) : (
        <Sheet>
          <ul aria-label={t("projects.other")} className="divide-y divide-v2-border">
            {shown.map((p) => (
              <li key={p.name} className="flex items-center gap-3 pr-3">
                <Link
                  to="/projects/$project"
                  params={{ project: p.name }}
                  className="flex min-w-0 flex-1 items-center gap-2.5 px-5 py-3 text-sm focus-inset hover:bg-v2-surface-hover"
                >
                  <ProjectIcon icon={p.icon} />
                  <span className="truncate font-medium" translate="no">
                    {p.name}
                  </span>
                </Link>
                {p.adoptable ? <AdoptMenu namespace={p.name} /> : null}
              </li>
            ))}
          </ul>
        </Sheet>
      )}
      {matching.length > limit ? (
        <div>
          <Button variant="ghost" size="sm" onClick={() => setAll(!all)} aria-expanded={all}>
            <CaretDownIcon aria-hidden="true" data-icon="inline-start" />
            {all ? t("cluster.fewer") : t("cluster.more", matching.length - limit)}
          </Button>
        </div>
      ) : null}
    </div>
  )
}

/** No project to show; one who may not create projects is sent to an admin. */
function NoProjects({ denied }: { denied: boolean }) {
  const t = useT()
  return (
    <Empty size="sm">
      <EmptyHeader>
        <EmptyMedia>
          <Illustration kind="empty" seed="projects" />
        </EmptyMedia>
        <EmptyTitle>{t("cluster.noProjects")}</EmptyTitle>
        <EmptyDescription>
          {denied ? t("projects.noneDenied") : t("projects.noneBody")}
        </EmptyDescription>
      </EmptyHeader>
    </Empty>
  )
}

function HiddenProjects({ count }: { count: number }) {
  const t = useT()
  if (count === 0) return null
  return <p className="type-meta text-muted-foreground">{t("projects.hidden", count)}</p>
}

/** Namespaces that are not projects yet, folded once there are projects. Nothing for a person who
 * may not create projects: adopting a namespace creates one. */
function OtherSection({ items, open }: { items: Schemas.ProjectSummary[]; open: boolean }) {
  const t = useT()
  const [showSystem, setShowSystem] = useState(false)
  const switchId = useId()
  const others = otherNamespaces(items, showSystem)
  if (mayAdoptNone(items)) return null
  return (
    <Collapsible defaultOpen={open}>
      <section aria-labelledby="projects-other" className="flex flex-col gap-3">
        <h2 id="projects-other">
          <CollapsibleTrigger variant="disclosure">
            <CaretRightIcon aria-hidden="true" />
            {t("projects.other")}
            <span className="type-meta text-tertiary tabular-nums">{others.length}</span>
          </CollapsibleTrigger>
        </h2>
        <CollapsibleContent>
          <div className="flex flex-col gap-3">
            <div className="flex flex-wrap items-center justify-between gap-x-6 gap-y-2">
              <p className="type-body text-secondary">{t("projects.otherAbout")}</p>
              <div className="flex items-center gap-2">
                <Switch id={switchId} checked={showSystem} onCheckedChange={setShowSystem} />
                <Label htmlFor={switchId}>{t("projects.showSystem")}</Label>
              </div>
            </div>
            <OtherNamespaces namespaces={others} />
          </div>
        </CollapsibleContent>
      </section>
    </Collapsible>
  )
}

export function ProjectsPage() {
  const t = useT()
  const search = route.useSearch()
  const navigate = useNavigate({ from: "/projects" })
  const projects = useQuery({ ...projectsQuery, refetchOnWindowFocus: "always" })
  const all = projects.data?.items ?? []
  const items = readable(all)
  const hidden = all.length - items.length
  const adopted = items
    .filter((p) => p.adopted)
    .toSorted((a, b) => projectRank(a) - projectRank(b) || a.name.localeCompare(b.name))

  return (
    <PageColumn gap="lg" className="mt-6 mb-12 md:mt-8">
      <PageHeader
        title={t("projects.title")}
        actions={
          projects.data ? (
            <NewProjectButton canCreate={projects.data.canCreate} taken={all.map((p) => p.name)} />
          ) : undefined
        }
      />
      {projects.isPending ? (
        <Skeleton variant="card" className="h-50" />
      ) : projects.isError ? (
        isStatus(projects.error, 403) ? (
          <Empty variant="outline">
            <EmptyHeader>
              <EmptyMedia>
                <Illustration kind="forbidden" />
              </EmptyMedia>
              <EmptyTitle>{t("projects.forbiddenTitle")}</EmptyTitle>
              <EmptyDescription>{toProblem(projects.error).detail}</EmptyDescription>
            </EmptyHeader>
          </Empty>
        ) : (
          <Problem error={projects.error} />
        )
      ) : (
        <>
          {adopted.length > 0 ? (
            <ProjectCollection
              projects={adopted}
              label={t("projects.title")}
              search={search}
              onSearch={(patch) =>
                void navigate({ search: (previous) => ({ ...previous, ...patch }), replace: true })
              }
            />
          ) : (
            <NoProjects denied={projects.data.canCreate.denied === true} />
          )}
          <HiddenProjects count={hidden} />
          <OtherSection items={items} open={adopted.length === 0} />
        </>
      )}
    </PageColumn>
  )
}
