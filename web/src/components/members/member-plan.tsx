import { useMutation, useQuery, type UseQueryResult } from "@tanstack/react-query"
import type { ReactNode } from "react"
import CaretLeftIcon from "~icons/ph/caret-left"

import { isStatus, type Schemas } from "@/api/client"
import {
  applyMemberChange,
  memberPlanQuery,
  refreshMembers,
  type MemberChange,
} from "@/api/members"
import { WrittenList, writeAction } from "@/components/cluster-plan"
import { DescribeYaml } from "@/components/describe-yaml"
import { Consequence, Frame, type Step } from "@/components/members/frame"
import { LoadingRows } from "@/components/page"
import { SealedFooter } from "@/components/plan/sealed-footer"
import { Problem } from "@/components/problem"
import { YamlDiff } from "@/components/yaml"
import { projectNamesQuery } from "@/api/queries/projects"
import { useT } from "@/i18n"
import { writeCounts } from "@/model/members"
import { projectMention } from "@/model/project"
import { Button } from "@zeabur-oss/design-system/components/button"

type Applied = Schemas.MemberApplied & { link?: Schemas.SetupLinkView }

export interface PlanWords {
  consequence?: string
  lines: string[]
  /** The values the change sets, after the lines. */
  values?: ReactNode
  action: string
  destructive?: boolean
  /** Back to the form; Cancel when there is none. */
  onBack?: () => void
  /** What apply made, with an invitation's link from the plan. */
  onApplied: (applied: Applied) => void
}

type Plan = UseQueryResult<Schemas.MemberPlan>

// A write with the same YAML on both sides only checks that the object is still there.
const writesShown = (plan: Plan): Schemas.ClusterWrite[] =>
  (plan.data?.writes ?? []).filter(
    (write) => write.beforeYaml == null || write.beforeYaml !== write.afterYaml,
  )

/** A change to the members as its plan: what it does in words first, the objects it writes behind
 * Technical details, and the button that applies exactly that. Without a change there is no plan. */
export function useMemberPlan(
  change: MemberChange | undefined,
  words: PlanWords,
  onClose: () => void,
): Step | undefined {
  // Planning writes nothing, so it is a query.
  const plan = useQuery(memberPlanQuery(change))
  const apply = useMutation({
    mutationFn: ({ wanted, writes }: { wanted: MemberChange; writes: Schemas.ClusterWrite[] }) =>
      applyMemberChange(wanted, writes),
    onError: (error) => {
      refreshMembers()
      if (isStatus(error, 409)) void plan.refetch()
    },
  })
  if (!change) return undefined
  const run = ({ link, writes }: Schemas.MemberPlan) =>
    apply.mutate(
      { wanted: change, writes },
      {
        onSuccess: (applied) => {
          refreshMembers()
          words.onApplied({ ...applied, link: link ?? undefined })
        },
      },
    )
  return {
    body: (
      <div className="flex flex-col gap-3 text-sm">
        <PlanBody plan={plan} {...words} />
        {apply.isError && !plan.isError ? <Problem error={apply.error} /> : null}
      </div>
    ),
    footer: (
      <PlanFooter
        plan={plan}
        {...words}
        applying={apply.isPending}
        onApply={run}
        onClose={onClose}
      />
    ),
  }
}

function PlanBody({
  plan,
  consequence,
  lines,
  values,
}: { plan: Plan } & Pick<PlanWords, "consequence" | "lines" | "values">) {
  const t = useT()
  if (plan.isPending || plan.isFetching) return <LoadingRows label={t("plan.planning")} rows={3} />
  if (plan.isError) return <Problem error={plan.error} />
  const shown = writesShown(plan)
  return (
    <>
      {consequence ? <Consequence>{consequence}</Consequence> : null}
      {shown.length === 0 ? (
        <p>{t("members.plan.nothing")}</p>
      ) : (
        <>
          {lines.map((line, i) => (
            <p key={line} className={i > 0 || consequence ? "text-muted-foreground" : undefined}>
              {line}
            </p>
          ))}
          {values}
          <Writes writes={shown} />
        </>
      )}
    </>
  )
}

function PlanFooter({
  plan,
  action,
  destructive,
  applying,
  onBack,
  onApply,
  onClose,
}: {
  plan: Plan
  applying: boolean
  onApply: (plan: Schemas.MemberPlan) => void
  onClose: () => void
} & Pick<PlanWords, "action" | "destructive" | "onBack">) {
  const t = useT()
  const { data, isFetching } = plan
  const ready = data !== undefined && !isFetching
  return (
    <SealedFooter
      left={undefined}
      ready={ready}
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
        disabled={!ready || writesShown(plan).length === 0}
        loading={applying}
        onClick={() => (data ? onApply(data) : undefined)}
      >
        {action}
      </Button>
    </SealedFooter>
  )
}

/** A plan in a dialog of its own. */
export function MemberPlan({
  title,
  change,
  onClose,
  ...words
}: PlanWords & { title: string; change: MemberChange; onClose: () => void }) {
  const step = useMemberPlan(change, words, onClose)
  return (
    <Frame title={title} wide onClose={onClose} footer={step?.footer}>
      {step?.body}
    </Frame>
  )
}

/** A project as a plan's sentence names it: "Shop (shop)", or "blog" when it has no other name. */
export function useProjectMention(): (project: string) => string {
  const t = useT()
  const projects = useQuery(projectNamesQuery)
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
