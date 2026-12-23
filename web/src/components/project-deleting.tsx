// A project whose Namespace is Terminating: what is left and, when the deletion stalls, which
// objects hold it and Force delete, a plan that removes their finalizers.
import { useQuery } from "@tanstack/react-query"
import { Link } from "@tanstack/react-router"
import TrashIcon from "~icons/ph/trash"

import type { Schemas } from "@/api/client"
import { namespaceQuery } from "@/api/queries"
import { DocsLink } from "@/components/docs-link"
import { usePlanner } from "@/components/plan/planner"
import { Alert, AlertDescription, AlertTitle } from "@zeabur-oss/design-system/components/alert"
import { Button } from "@zeabur-oss/design-system/components/button"
import { useI18n, useT, type Translate } from "@/i18n"
import { formatAgo } from "@/lib/format"
import { useProjectSummary } from "@/lib/project-name"
import { heldKind } from "@/model/project-deletion"

const POLL_MS = 5_000

export function ProjectDeleting({ project, className }: { project: string; className?: string }) {
  const t = useT()
  const { locale } = useI18n()
  const deleting = useProjectSummary(project)?.deleting ?? false
  const namespace = useQuery({
    ...namespaceQuery(project),
    enabled: deleting,
    refetchInterval: POLL_MS,
    retry: false,
  })
  if (!deleting) return null
  if (namespace.isError)
    return (
      <Alert variant="default" role="status" className={className}>
        <TrashIcon aria-hidden="true" />
        <AlertTitle>{t("deleting.gone")}</AlertTitle>
        <AlertDescription>
          <Link to="/projects" className="text-foreground hover:underline">
            {t("deleting.toProjects")}
          </Link>
        </AlertDescription>
      </Alert>
    )
  const state = namespace.data?.deleting
  const stalled = state?.stalled ?? false
  return (
    <Alert variant={stalled ? "warn" : "info"} role="status" className={className}>
      <TrashIcon aria-hidden="true" />
      <AlertTitle>{t("deleting.title")}</AlertTitle>
      <AlertDescription>
        <p>{state ? progressText(t, locale, state) : t("deleting.body")}</p>
        {state && stalled ? <Held project={project} held={state.held} /> : null}
      </AlertDescription>
    </Alert>
  )
}

/** What the project waits for and Force delete; without objects to name, who can see them. */
function Held({ project, held }: { project: string; held: Schemas.HeldObject[] }) {
  const t = useT()
  if (held.length === 0) return <p>{t("deleting.heldUnread")}</p>
  return (
    <div className="mt-3 flex min-w-0 flex-col gap-3">
      <div className="flex min-w-0 flex-col gap-1">
        <div>{t("deleting.held")}</div>
        <ul className="flex min-w-0 flex-col gap-0.5">
          {held.map((h) => (
            <li
              key={`${h.resource}.${h.group}/${h.name}`}
              className="break-words font-medium text-foreground"
              translate="no"
            >
              {heldKind(h)} {h.name}
            </li>
          ))}
        </ul>
      </div>
      <div>{t("deleting.forceHint")}</div>
      <div className="flex flex-wrap items-center gap-x-4 gap-y-2">
        <ForceDelete project={project} />
        <span className="flex">
          <DocsLink page="configure/delete-project" anchor={t("deleting.docsAnchor")}>
            {t("deleting.docs")}
          </DocsLink>
        </span>
      </div>
    </div>
  )
}

function progressText(t: Translate, locale: string, state: Schemas.ProjectDeleting): string {
  const named = state.stalled && state.held.length > 0
  const left = (named ? [] : state.remaining).map((r) =>
    t("deleting.count", r.group ? `${r.resource}.${r.group}` : r.resource, r.count),
  )
  return [
    t(state.stalled ? "deleting.slow" : "deleting.body"),
    t("deleting.since", formatAgo(state.startedAt, locale)),
    left.length > 0 ? t("deleting.left", t("common.list", left)) : "",
  ]
    .filter(Boolean)
    .join(t("common.gap"))
}

function ForceDelete({ project }: { project: string }) {
  const t = useT()
  const planner = usePlanner(project, undefined, true)
  return (
    <>
      <Button
        variant="outline"
        size="sm"
        onClick={() =>
          planner.plan({
            title: t("title.forceDeleteProject", project),
            changes: [{ op: "forceDeleteProject" }],
          })
        }
      >
        {t("deleting.force")}
      </Button>
      {planner.dialog}
    </>
  )
}
