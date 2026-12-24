// An apply that stopped after it wrote something, or whose last answer was lost. The dialog stays
// until the person closes it.
import WarningCircleIcon from "~icons/ph/warning-circle"

import { toProblem, type Problem as ProblemBody, type Schemas } from "@/api/client"
import { fallback, type After } from "@/components/plan/shell"
import type { PlanAsk } from "@/components/plan/planner"
import type { Reviewed } from "@/components/plan/replan"
import { Problem } from "@/components/problem"
import { useT, type Translate } from "@/i18n"
import { kindName } from "@/i18n/kind-name"
import {
  onlyCreates,
  restOf,
  verdictOf,
  verdictOfRefusal,
  withoutRefused,
  type Uncertain,
} from "@/model/effects"
import { cleanupOf } from "@/model/undo"
import { Alert, AlertDescription } from "@zeabur-oss/design-system/components/alert"
import { Button } from "@zeabur-oss/design-system/components/button"
import {
  Dialog,
  DialogBody,
  DialogContent,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "@zeabur-oss/design-system/components/dialog"

export interface Stopped {
  project: string
  ask: PlanAsk
  /** The plan the person confirmed. */
  plan: Reviewed
  problem: ProblemBody
  /** What the page that asked does once the rest is applied. */
  onApplied?: () => void
}

export function StoppedDialog({ stopped, onClose }: { stopped: Stopped; onClose: () => void }) {
  const t = useT()
  const { project, ask, plan, problem, onApplied } = stopped
  const rest = restOf(ask.changes, plan, problem)
  const created = onlyCreates(ask.changes)
    ? cleanupOf(
        problem.applied ?? [],
        plan.objects.map(({ target }) => target),
      )
    : []
  const open = (asked: PlanAsk, reviewed?: Reviewed, after?: After) => {
    onClose()
    fallback.open(project, asked, reviewed, after)
  }
  return (
    <Dialog open onOpenChange={(next) => (next ? undefined : onClose())}>
      <DialogContent aria-describedby={undefined}>
        <DialogHeader closeLabel={t("common.close")}>
          <DialogTitle>{t("effects.title", ask.title)}</DialogTitle>
        </DialogHeader>
        <DialogBody>
          <div className="flex flex-col gap-3">
            <Problem problem={problem} />
            <NotSent targets={rest.notSent} />
          </div>
        </DialogBody>
        <DialogFooter>
          {created.length > 0 ? (
            <Button
              variant="ghost"
              size="sm"
              onClick={() =>
                open({ title: t("create.cleanupTitle", created.length), changes: created })
              }
            >
              {t("create.deleteCreated", created.length)}
            </Button>
          ) : null}
          {rest.changes.length > 0 ? (
            <Button
              size="sm"
              onClick={() =>
                open({ ...ask, changes: rest.changes }, plan, {
                  uncertain: rest.uncertain,
                  onApplied,
                })
              }
            >
              {t("effects.review")}
            </Button>
          ) : null}
        </DialogFooter>
      </DialogContent>
    </Dialog>
  )
}

function NotSent({ targets }: { targets: Schemas.PlanTarget[] }) {
  const t = useT()
  if (targets.length === 0) return null
  return (
    <p className="type-body text-pretty break-words text-secondary">
      {t(
        "effects.notSent",
        targets.map(({ kind, name }) => `${kindName(t, kind)} ${name}`),
      )}
    </p>
  )
}

const nameOf = (t: Translate, { kind, name }: Schemas.AppliedObject) =>
  `${kindName(t, kind)} ${name}`

/** What the new plan says about the write whose answer was lost. */
export function UncertainNow({
  uncertain,
  reviewed,
  plan,
}: {
  uncertain: Uncertain
  reviewed: Reviewed
  plan: Reviewed
}) {
  const t = useT()
  const verdict = verdictOf(uncertain.object, reviewed, plan)
  return (
    <Said calm={verdict === "made" || verdict === "notMade"}>
      {t(`effects.now.${verdict}`, nameOf(t, uncertain.object))}
    </Said>
  )
}

/** The refusal of a plan made again. When it is about the write whose answer was lost, it answers
 * what became of that write. The other changes can go on without one whose object is already gone,
 * or already there. */
export function RefusedAgain({
  uncertain,
  error,
  ask,
  reopen,
}: {
  uncertain?: Uncertain
  error: unknown
  ask: PlanAsk
  reopen: (ask: PlanAsk) => void
}) {
  const t = useT()
  const refusal = toProblem(error)
  const verdict = uncertain && verdictOfRefusal(uncertain, refusal)
  const others = withoutRefused(ask.changes, refusal)
  return (
    <>
      {uncertain ? (
        <Said calm={verdict === "made"}>
          {t(`effects.now.${verdict ?? "unread"}`, nameOf(t, uncertain.object))}
        </Said>
      ) : null}
      {verdict ? null : <Problem error={error} />}
      {others ? (
        <div>
          <Button variant="outline" size="sm" onClick={() => reopen({ ...ask, changes: others })}>
            {t("effects.others")}
          </Button>
        </div>
      ) : null}
    </>
  )
}

function Said({ calm = false, children }: { calm?: boolean; children: string }) {
  return (
    <Alert variant={calm ? "info" : "warn"} role="status">
      <WarningCircleIcon aria-hidden="true" />
      <AlertDescription>{children}</AlertDescription>
    </Alert>
  )
}
