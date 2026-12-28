import { useMutation, useQuery } from "@tanstack/react-query"
import { useState, type ReactNode } from "react"

import { aiRemovalPlanQuery, refreshAiBuilder, type AiPlan } from "@/api/ai-builder"
import * as zeabur from "@/api/zeabur"
import { Outcome } from "@/components/ai-builder/outcome"
import { PlanDiffs, PlanFrame } from "@/components/cluster-plan"
import { GroupRow } from "@/components/group"
import { useProjectTitle } from "@/components/members/access"
import { useT } from "@/i18n"
import { aiOutcome, providerName, type AiSettings, type Outcome as Done } from "@/model/ai-builder"
import { Card } from "@zeabur-oss/design-system/components/card"

export function RemoveAiBuilder({
  settings,
  onClose,
}: {
  settings: AiSettings
  onClose: () => void
}) {
  const t = useT()
  const [done, setDone] = useState<Done>()
  const plan = useQuery(aiRemovalPlanQuery)
  const apply = useMutation({
    mutationFn: async ({ id }: AiPlan) =>
      await zeabur.applyAiBuilder({ planId: id, request: { op: "remove" } }),
    onSuccess: async (applied) => {
      await refreshAiBuilder()
      const outcome = aiOutcome({ op: "remove" }, applied)
      if (outcome.kind === "done") return onClose()
      setDone(outcome)
      await plan.refetch()
    },
  })
  return (
    <PlanFrame
      title={t("aiBuilder.remove")}
      plan={plan}
      apply={apply}
      action={t(done ? "common.retry" : "aiBuilder.remove")}
      destructive
      ready={(data) => !!data && data.writes.length > 0}
      wide={false}
      onClose={onClose}
    >
      {(data) => (
        <>
          {done ? <Outcome done={done} before removing /> : null}
          <PlanDiffs
            writes={data.writes}
            describe={<Consequences plan={data} settings={settings} />}
          />
        </>
      )}
    </PlanFrame>
  )
}

/** Which services wait, then what is deleted, affected and kept. */
function Consequences({ plan, settings }: { plan: AiPlan; settings: AiSettings }) {
  const t = useT()
  const title = useProjectTitle()
  const list = (projects: string[]) => t("common.list", projects.map(title))
  const affected = Object.entries(plan.services).filter(([, names]) => names.length > 0)
  const count = affected.reduce((sum, [, names]) => sum + names.length, 0)
  const provider = settings.agent?.provider
  const keys = plan.projects
    .filter((p) => p.change === "disable" || p.change === "cleanUp")
    .map((p) => p.project)
  const unread = plan.unreadProjects
  return (
    <div className="flex flex-col gap-4">
      <div className="flex flex-col gap-1 type-body">
        {count > 0 ? (
          <p>{t("aiBuilder.remove.services", count)}</p>
        ) : unread.length === 0 ? (
          <p>{t("aiBuilder.remove.noServices")}</p>
        ) : null}
        {unread.length > 0 ? <p>{t("aiBuilder.remove.unread", list(unread))}</p> : null}
      </div>
      <Part title={t("aiBuilder.remove.deleted")}>
        {settings.exists ? (
          <GroupRow
            title={t(
              "aiBuilder.remove.settings",
              provider ? providerName(provider) : t("aiBuilder.anyProvider"),
            )}
            sub={keys.length > 0 ? t("aiBuilder.remove.keys", list(keys)) : undefined}
          />
        ) : (
          <GroupRow title={t("aiBuilder.remove.onlyKeys", list(keys))} />
        )}
      </Part>
      {affected.length > 0 ? (
        <Part title={t("aiBuilder.remove.affected")}>
          {affected.map(([project, names]) => (
            <GroupRow
              key={project}
              title={t("common.list", names)}
              sub={t("aiBuilder.remove.where", title(project))}
            />
          ))}
        </Part>
      ) : null}
      <Part title={t("aiBuilder.remove.kept")}>
        <GroupRow title={t("aiBuilder.remove.running")} sub={t("aiBuilder.remove.runningHint")} />
      </Part>
    </div>
  )
}

function Part({ title, children }: { title: string; children: ReactNode }) {
  return (
    <section aria-label={title} className="flex flex-col gap-1.5">
      <h3 className="type-body font-medium text-main">{title}</h3>
      <Card variant="list">{children}</Card>
    </section>
  )
}
