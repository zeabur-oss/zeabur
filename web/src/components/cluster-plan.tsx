import { ListRow } from "@zeabur-oss/design-system/components/list-row"
import { Card } from "@zeabur-oss/design-system/components/card"
// The pieces of a plan dialog: its writes, and a footer that applies the plan, until it runs out
// when it has an expiry.
import type { UseMutationResult, UseQueryResult } from "@tanstack/react-query"
import type { ReactNode } from "react"

import type { Schemas } from "@/api/client"
import { DescribeYaml } from "@/components/describe-yaml"
import { Frame } from "@/components/members/frame"
import { LoadingRows } from "@/components/page"
import { COUNTDOWN_FROM_SECONDS, clock, useSecondsLeft } from "@/components/plan/expiry"
import { Problem } from "@/components/problem"
import { YamlDiff } from "@/components/yaml"
import { useT } from "@/i18n"
import { kindName } from "@/i18n/kind-name"
import { Button } from "@zeabur-oss/design-system/components/button"

/** A plan dialog: planning, then what the plan does, and a footer that applies it. */
export function PlanFrame<P extends object>({
  title,
  plan,
  apply,
  action,
  destructive,
  ready = (data) => data !== undefined,
  what,
  other,
  onClose,
  children,
}: {
  title: string
  plan: UseQueryResult<P>
  apply: UseMutationResult<unknown, Error, P>
  action: string
  destructive?: boolean
  /** The plan has something to apply. */
  ready?: (data: P | undefined) => boolean
  what?: string
  /** Another way to go, beside the action. */
  other?: ReactNode
  onClose: () => void
  children: (data: P) => ReactNode
}) {
  const t = useT()
  return (
    <Frame
      title={title}
      onClose={onClose}
      footer={
        <PlanFooter
          expiresAt={expiresAt(plan.data)}
          ready={!plan.isFetching && ready(plan.data)}
          action={action}
          destructive={destructive}
          applying={apply.isPending}
          other={other}
          onCancel={onClose}
          onReplan={() => void plan.refetch()}
          onApply={() => plan.data && apply.mutate(plan.data)}
        />
      }
    >
      {plan.isPending || plan.isFetching ? (
        <LoadingRows label={t("plan.planning")} rows={3} />
      ) : plan.isError ? (
        <Problem error={plan.error} what={what} />
      ) : (
        children(plan.data)
      )}
      {apply.isError ? <Problem error={apply.error} what={what} /> : null}
    </Frame>
  )
}

/** When `data` stops applying: the expiry of a plan that has one. */
function expiresAt(data: object | undefined): string | undefined {
  return data && "expiresAt" in data && typeof data.expiresAt === "string"
    ? data.expiresAt
    : undefined
}

function PlanFooter({
  expiresAt,
  ready,
  action,
  destructive = false,
  applying,
  other,
  onCancel,
  onReplan,
  onApply,
}: {
  /** When the plan stops working; absent for one that does not expire. */
  expiresAt: string | undefined
  /** Planned, and not planning again. */
  ready: boolean
  action: string
  destructive?: boolean
  applying: boolean
  other?: ReactNode
  onCancel: () => void
  onReplan: () => void
  onApply: () => void
}) {
  const t = useT()
  const left = useSecondsLeft(expiresAt)
  const expired = left !== undefined && left <= 0
  return (
    <div className="flex w-full flex-wrap items-center gap-2">
      <Button variant="ghost" onClick={onCancel}>
        {t("plan.cancel")}
      </Button>
      {ready ? <Expiry left={left} /> : null}
      <span className="ml-auto flex flex-wrap justify-end gap-2">
        {other}
        {expired ? (
          <Button variant="secondary" onClick={onReplan}>
            {t("plan.replan")}
          </Button>
        ) : (
          <Button
            variant={destructive ? "destructive" : "default"}
            disabled={!ready}
            loading={applying}
            onClick={onApply}
          >
            {action}
          </Button>
        )}
      </span>
    </div>
  )
}

function Expiry({ left }: { left: number | undefined }) {
  const t = useT()
  if (left === undefined || left >= COUNTDOWN_FROM_SECONDS) return null
  return (
    <span className="type-meta text-secondary tabular-nums">
      {left <= 0 ? t("plan.expired") : t("plan.expiresIn", clock(left))}
    </span>
  )
}

/** What `write` does to its object, as a plan line says it. */
export function writeAction({
  write,
  beforeYaml,
}: Schemas.ClusterWrite): "create" | "patch" | "delete" {
  if (write.type === "delete") return "delete"
  if (write.type === "create" || (write.type === "apply" && !beforeYaml)) return "create"
  return "patch"
}

/** `writes` without a change to an object the plan itself adds: to a reader the two are one. */
function byObject(writes: Schemas.ClusterWrite[]): Schemas.ClusterWrite[] {
  const added = new Set<string>()
  return writes.filter((write) => {
    const { kind, namespace, name } = write.target
    const object = `${kind}/${namespace ?? ""}/${name}`
    const action = writeAction(write)
    if (action === "create") added.add(object)
    return action !== "patch" || !added.has(object)
  })
}

/** One line for each object a cluster plan writes, said by `line`. */
export function ClusterWriteLines({
  writes,
  line,
}: {
  writes: Schemas.ClusterWrite[]
  line: (write: Schemas.ClusterWrite) => string
}) {
  const t = useT()
  if (writes.length === 0) return <p>{t("clusterBackups.plan.nothing")}</p>
  return (
    <ul className="flex flex-col gap-1">
      {byObject(writes).map((w) => (
        <li key={`${w.write.type}/${w.target.kind}/${w.target.namespace ?? ""}/${w.target.name}`}>
          {line(w)}
        </li>
      ))}
    </ul>
  )
}

/** Each object a plan writes, as a diff from what is there now. */
export function PlanDiffs({
  writes,
  describe,
}: {
  writes: Schemas.ClusterWrite[]
  /** What the plan does in the page's own words, in place of the list of objects. */
  describe?: ReactNode
}) {
  const t = useT()
  const state = {
    create: "plan.create",
    patch: "members.plan.changed",
    delete: "plan.delete",
  } as const
  const stateOf = (write: Schemas.ClusterWrite) => t(state[writeAction(write)])
  return (
    <DescribeYaml
      describe={
        describe ?? (
          <WrittenList
            items={byObject(writes).map((write) => ({
              kind: write.target.kind,
              name: write.target.name,
              state: stateOf(write),
              place: write.target.namespace,
            }))}
          />
        )
      }
      yaml={
        <div className="flex flex-col gap-4">
          {writes.map((write) => (
            <WriteSection
              key={`${write.write.type}/${write.target.namespace}/${write.target.kind}/${write.target.name}`}
              label={`${write.target.kind}/${write.target.name}`}
              meta={write.target.namespace ?? ""}
            >
              <YamlDiff before={write.beforeYaml ?? ""} after={write.afterYaml ?? ""} />
            </WriteSection>
          ))}
        </div>
      }
    />
  )
}

/** What a plan writes, by the plain name of each kind. */
export function WrittenList({
  items,
}: {
  items: { kind: string; name: string; state: string; place?: string }[]
}) {
  const t = useT()
  return (
    <ul className="flex flex-col gap-1.5 text-sm">
      {items.map((item) => (
        <ListRow
          key={`${item.state}:${item.place ?? ""}/${item.kind}/${item.name}`}
          title={
            <div className="flex min-w-0 flex-wrap items-baseline gap-x-2">
              <span>{kindName(t, item.kind)}</span>
              <span className="min-w-0 font-mono break-all" translate="no">
                {item.name}
              </span>
              <span className="type-meta text-secondary">{item.state}</span>
              {item.place ? (
                <span className="type-meta text-secondary" translate="no">
                  {item.place}
                </span>
              ) : null}
            </div>
          }
        />
      ))}
    </ul>
  )
}

function WriteSection({
  label,
  meta,
  children,
}: {
  label: string
  meta: string
  children: ReactNode
}) {
  return (
    <Card
      role="region"
      aria-label={label}
      title={
        <span className="min-w-0 font-mono text-sm font-medium break-all" translate="no">
          {label}
          <span className="ml-2 font-sans font-normal type-meta text-secondary">{meta}</span>
        </span>
      }
    >
      {children}
    </Card>
  )
}
