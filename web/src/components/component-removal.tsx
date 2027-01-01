// The question before a component is removed: what stops, who uses it, and what stays.
import { useQuery } from "@tanstack/react-query"
import { useState } from "react"
import CaretRightIcon from "~icons/ph/caret-right"

import type { Schemas } from "@/api/client"
import { componentPlanQuery, componentUsersQuery } from "@/api/queries/components"
import { useSummaryOf } from "@/components/component-entries"
import { Conflicts } from "@/components/component-notices"
import { ComponentSteps } from "@/components/component-steps"
import { UsedBy } from "@/components/component-users"
import { LoadingRows } from "@/components/page"
import { Problem } from "@/components/problem"
import { useT } from "@/i18n"
import { startInstall } from "@/model/installs"
import { conflictsOf, takeOverOf } from "@/model/component-plan"
import { Button } from "@zeabur-oss/design-system/components/button"
import {
  Collapsible,
  CollapsibleContent,
  CollapsibleTrigger,
} from "@zeabur-oss/design-system/components/collapsible"
import {
  Dialog,
  DialogBody,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "@zeabur-oss/design-system/components/dialog"

/** The plan, once the person can also see who uses the component or that nothing tells. */
function useRemovalPlan(id: string, takeOver: Schemas.TakeOver[]) {
  const { data, error } = useQuery(componentPlanQuery(id, { action: "remove", takeOver }))
  const users = useQuery(componentUsersQuery(id))
  return { plan: users.isPending ? undefined : data, error }
}

export function RemovalDialog({
  component,
  onClose,
  onStart,
}: {
  component: Schemas.Component
  onClose: () => void
  onStart: () => void
}) {
  const t = useT()
  const { id, displayName: name } = component
  const summary = useSummaryOf()(component)
  const [takeOver, setTakeOver] = useState<Schemas.TakeOver[]>([])
  const { plan, error } = useRemovalPlan(id, takeOver)
  const conflicts = plan ? conflictsOf(plan) : []
  const remove = () => {
    if (!plan?.next || error) return
    startInstall({ id, name, action: "remove", values: {}, takeOver }, plan)
    onStart()
  }
  return (
    <Dialog open onOpenChange={(open) => (open ? undefined : onClose())}>
      <DialogContent>
        <DialogHeader closeLabel={t("common.close")}>
          <DialogTitle>{t("installer.removeTitle", name)}</DialogTitle>
          <DialogDescription>{summary}</DialogDescription>
        </DialogHeader>
        <DialogBody>
          <div className="flex flex-col gap-5">
            <UsedBy id={id} />
            {error ? <Problem error={error} /> : null}
            {plan ? <RemovalPlan plan={plan} name={name} conflicts={conflicts} /> : null}
            {plan || error ? null : <LoadingRows label={t("plan.planning")} rows={2} />}
          </div>
        </DialogBody>
        <DialogFooter>
          <Button variant="ghost" size="sm" onClick={onClose}>
            {t("plan.cancel")}
          </Button>
          {conflicts.length > 0 ? (
            <Button
              variant="outline"
              size="sm"
              onClick={() => setTakeOver([...takeOver, ...takeOverOf(conflicts)])}
            >
              {t("components.takeOver")}
            </Button>
          ) : error ? null : (
            <Button variant="destructive" size="sm" disabled={!plan?.next} onClick={remove}>
              {t("settings.removeCommand")}
            </Button>
          )}
        </DialogFooter>
      </DialogContent>
    </Dialog>
  )
}

function RemovalPlan({
  plan,
  name,
  conflicts,
}: {
  plan: Schemas.ComponentPlan
  name: string
  conflicts: Schemas.ObjectWrite[]
}) {
  const t = useT()
  // Zeabur writes another component again, without the values of the one removed.
  const rewritten = new Set(
    plan.steps.filter((s) => s.writes.some((w) => w.op === "apply")).map((s) => s.component),
  )
  return (
    <>
      <Conflicts writes={conflicts} />
      {rewritten.size > 0 ? (
        <p className="type-body text-pretty text-secondary">
          {t("components.rewrite", t("common.list", [...rewritten]), name)}
        </p>
      ) : null}
      <Leftovers items={plan.leftovers} />
      <Collapsible>
        <CollapsibleTrigger variant="disclosure">
          <CaretRightIcon aria-hidden="true" />
          {t("components.removalSteps")}
        </CollapsibleTrigger>
        <CollapsibleContent>
          <div className="pt-3">
            <ComponentSteps plan={plan} />
          </div>
        </CollapsibleContent>
      </Collapsible>
    </>
  )
}

/** The objects that a removal leaves in the cluster. */
export function Leftovers({ items }: { items: string[] }) {
  const t = useT()
  if (items.length === 0) return null
  return (
    <section className="flex flex-col gap-2">
      <h3 className="type-body font-medium text-main">{t("components.leftovers")}</h3>
      <p className="type-body text-pretty text-secondary">{t("components.leftoversWhy")}</p>
      <ul className="flex flex-col gap-1 type-mono break-all" translate="no">
        {items.map((item) => (
          <li key={item}>{item}</li>
        ))}
      </ul>
    </section>
  )
}
