// An apply that stopped after it wrote something, or whose answer was lost. The dialog stays until
// the person closes it.
import WarningCircleIcon from "~icons/ph/warning-circle"

import { toProblem, type Schemas } from "@/api/client"
import { fallback, type After, type OnApplied } from "@/components/plan/shell"
import type { PlanAsk, PlanHooks } from "@/components/plan/planner"
import type { Reviewed } from "@/components/plan/replan"
import { Problem } from "@/components/problem"
import { useT, type Translate } from "@/i18n"
import { kindName } from "@/i18n/kind-name"
import {
  accepted,
  existsNow,
  onlyCreates,
  resumeOf,
  verdictOf,
  type Unfinished,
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
  ending: Unfinished
  /** What the page that asked does once the rest is applied. */
  onApplied?: OnApplied
  hooks?: PlanHooks
}

export function StoppedDialog({ stopped, onClose }: { stopped: Stopped; onClose: () => void }) {
  const t = useT()
  const { project, ask, plan, ending, onApplied, hooks } = stopped
  const { problem } = ending
  const unknown = ending.end === "unknown"
  const notSent = problem.failed
    ? plan.objects.slice(problem.failed.step + 1).map(({ target }) => target)
    : []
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
          <DialogTitle>
            {t(unknown ? "effects.unknownTitle" : "effects.title", ask.title)}
          </DialogTitle>
        </DialogHeader>
        <DialogBody>
          <div className="flex flex-col gap-3">
            {unknown ? <Said>{t("effects.unknown")}</Said> : <Problem problem={problem} />}
            {problem.failed && !problem.unknown && ask.changes.every((c) => c.op === "restart") ? (
              <Said>
                {t(
                  "serviceMenu.failed",
                  t(
                    "common.list",
                    [problem.failed.object, ...notSent].map((o) => o.name),
                  ),
                )}
              </Said>
            ) : (
              <NotSent targets={notSent} />
            )}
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
          <Button
            size="sm"
            onClick={() =>
              open({ ...ask, resume: resumeOf(plan, problem, ask.resume) }, plan, {
                uncertain: problem.unknown ?? undefined,
                onApplied,
                hooks,
              })
            }
          >
            {t("effects.review")}
          </Button>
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
  uncertain: Schemas.AppliedObject
  reviewed: Reviewed
  plan: Reviewed
}) {
  const t = useT()
  const verdict = verdictOf(uncertain, reviewed, plan)
  return (
    <Said calm={verdict === "made" || verdict === "notMade"}>
      {t(`effects.now.${verdict}`, nameOf(t, uncertain))}
    </Said>
  )
}

/** The refusal of a plan. When it says that the object whose answer was lost is there, the person
 * can take it as it is and go on with the others. */
export function RefusedAgain({
  uncertain,
  error,
  ask,
  reopen,
}: {
  uncertain?: Schemas.AppliedObject
  error: unknown
  ask: PlanAsk
  reopen: (ask: PlanAsk) => void
}) {
  const t = useT()
  if (!uncertain) return <Problem error={error} />
  const name = nameOf(t, uncertain)
  if (!existsNow(uncertain, toProblem(error)))
    return (
      <>
        <Said>{t("effects.now.unread", name)}</Said>
        <Problem error={error} />
      </>
    )
  const resume = accepted(ask.resume ?? [], uncertain)
  return (
    <>
      <Said>{t("effects.now.exists", name)}</Said>
      {resume.some(({ done }) => !done) ? (
        <div>
          <Button variant="outline" size="sm" onClick={() => reopen({ ...ask, resume })}>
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
