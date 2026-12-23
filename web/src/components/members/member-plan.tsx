import { useMutation, useQuery } from "@tanstack/react-query"
import CaretLeftIcon from "~icons/ph/caret-left"

import type { Schemas } from "@/api/client"
import {
  applyMemberChange,
  memberPlanQuery,
  refreshMembers,
  type MemberChange,
} from "@/api/members"
import { WrittenList, writeAction } from "@/components/cluster-plan"
import { DescribeYaml } from "@/components/describe-yaml"
import { Consequence, Frame } from "@/components/members/frame"
import { LoadingRows } from "@/components/page"
import { SealedFooter } from "@/components/plan/sealed-footer"
import { Problem } from "@/components/problem"
import { YamlDiff } from "@/components/yaml"
import { projectsQuery } from "@/api/queries"
import { useT } from "@/i18n"
import { writeCounts } from "@/model/members"
import { projectMention } from "@/model/project"
import { Button } from "@zeabur-oss/design-system/components/button"

/** A change to the members as its plan: what it does in words first, the objects it writes behind
 * Technical details, and the button that applies exactly that. */
export function MemberPlan({
  title,
  change,
  consequence,
  lines,
  action,
  destructive,
  onBack,
  onClose,
  onApplied,
}: {
  title: string
  change: MemberChange
  consequence?: string
  lines: string[]
  action: string
  destructive?: boolean
  /** Back to the form; Cancel when there is none. */
  onBack?: () => void
  onClose: () => void
  /** What apply made, with an invitation's link from the plan. */
  onApplied: (applied: Schemas.MemberApplied & { link?: Schemas.SetupLinkView }) => void
}) {
  const t = useT()
  // Planning writes nothing, so it is a query.
  const plan = useQuery(memberPlanQuery(change))
  const apply = useMutation({
    mutationFn: (planned: Schemas.MemberPlan) => applyMemberChange(change, planned.writes),
    onSuccess: (applied, planned) => {
      refreshMembers()
      onApplied({ ...applied, link: planned.link ?? undefined })
    },
    onError: refreshMembers,
  })
  // A write with the same YAML on both sides only checks that the object is still there.
  const shown = (plan.data?.writes ?? []).filter(
    (write) => write.beforeYaml == null || write.beforeYaml !== write.afterYaml,
  )
  const nothing = plan.data !== undefined && shown.length === 0
  const ready = plan.data && !plan.isFetching
  return (
    <Frame
      title={title}
      wide
      onClose={onClose}
      footer={
        <SealedFooter
          left={undefined}
          ready={Boolean(ready)}
          onReplan={() => void plan.refetch()}
          back={
            onBack ? (
              <Button variant="outline" size="sm" onClick={onBack}>
                <CaretLeftIcon aria-hidden="true" data-icon="inline-start" />
                {t("plan.back")}
              </Button>
            ) : (
              <Button variant="ghost" size="sm" onClick={onClose}>
                {t("plan.cancel")}
              </Button>
            )
          }
        >
          <Button
            size="sm"
            variant={destructive ? "destructive" : "default"}
            disabled={!ready || nothing}
            loading={apply.isPending}
            onClick={() => plan.data && apply.mutate(plan.data)}
          >
            {action}
          </Button>
        </SealedFooter>
      }
    >
      {plan.isPending || plan.isFetching ? (
        <LoadingRows label={t("plan.planning")} rows={3} />
      ) : plan.isError ? (
        <Problem error={plan.error} />
      ) : (
        <>
          {consequence ? <Consequence>{consequence}</Consequence> : null}
          {nothing ? (
            <p>{t("members.plan.nothing")}</p>
          ) : (
            lines.map((line, i) => (
              <p key={line} className={i > 0 || consequence ? "text-muted-foreground" : undefined}>
                {line}
              </p>
            ))
          )}
          {shown.length > 0 ? <Writes writes={shown} /> : null}
        </>
      )}
      {apply.isError ? <Problem error={apply.error} /> : null}
    </Frame>
  )
}

/** A project as a plan's sentence names it: "Shop (shop)", or "blog" when it has no other name. */
export function useProjectMention(): (project: string) => string {
  const t = useT()
  const projects = useQuery(projectsQuery)
  return (project) => {
    const { title, namespace } = projectMention(
      projects.data?.items.find((item) => item.name === project),
      project,
    )
    return namespace ? t("members.plan.project", title, namespace) : title
  }
}

function Writes({ writes }: { writes: Schemas.ClusterWrite[] }) {
  const t = useT()
  const counts = writeCounts(writes.map(writeAction))
  const said = [
    counts.create > 0 ? t("members.plan.creates", counts.create) : "",
    counts.patch > 0 ? t("members.plan.changes", counts.patch) : "",
    counts.delete > 0 ? t("members.plan.deletes", counts.delete) : "",
  ].filter(Boolean)
  return (
    <DescribeYaml
      describe={
        <div className="flex flex-col gap-2">
          <p className="text-sm">{said.join(t("common.sep"))}</p>
          <WrittenList
            items={writes.map((write) => ({
              kind: write.target.kind,
              name: write.target.name,
              state: stateOf(t, write),
              place: write.target.namespace || undefined,
            }))}
          />
        </div>
      }
      yaml={
        <div className="flex flex-col gap-4">
          {writes.map((write) => (
            <Written
              key={`${writeAction(write)}:${write.target.kind}/${write.target.namespace}/${write.target.name}`}
              write={write}
            />
          ))}
        </div>
      }
    />
  )
}

function stateOf(t: ReturnType<typeof useT>, write: Schemas.ClusterWrite): string {
  const action = writeAction(write)
  return action === "create"
    ? t("plan.create")
    : action === "delete"
      ? t("plan.delete")
      : t("members.plan.changed")
}

function Written({ write }: { write: Schemas.ClusterWrite }) {
  const t = useT()
  const mention = useProjectMention()
  const { kind, namespace } = write.target
  const name = `${kind}/${write.target.name}`
  const label = stateOf(t, write)
  const shown = write.beforeYaml != null || write.afterYaml != null
  return (
    <section aria-label={name} className="flex min-w-0 flex-col gap-2">
      <header className="flex min-w-0 flex-wrap items-baseline gap-x-2 gap-y-0.5">
        <span className="min-w-0 font-mono text-sm font-medium break-all" translate="no">
          {name}
        </span>
        {namespace ? (
          <span className="type-meta text-muted-foreground" translate="no">
            {t("members.plan.in", mention(namespace))}
          </span>
        ) : null}
        <span className="type-meta text-muted-foreground">{label}</span>
      </header>
      {shown ? (
        <YamlDiff before={write.beforeYaml ?? ""} after={write.afterYaml ?? ""} />
      ) : (
        <p className="type-meta text-muted-foreground">{t("members.plan.notShown")}</p>
      )}
    </section>
  )
}
