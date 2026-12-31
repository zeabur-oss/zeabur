// An apply that stopped after it wrote something, or whose answer was lost. The dialog stays until
// the person closes it.
import WarningCircleIcon from "~icons/ph/warning-circle"

import type { Schemas } from "@/api/client"
import { Effects } from "@/components/effects"
import { carryOut, type Confirmed } from "@/components/plan/outcome"
import { fallback } from "@/components/plan/shell"
import { Problem } from "@/components/problem"
import { useT, type Translate } from "@/i18n"
import { kindName } from "@/i18n/kind-name"
import { changesLeft, nextOf, onlyCreates, type Unfinished } from "@/model/effects"
import { cleanupOf, deletionsOf } from "@/model/undo"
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
  /** The plan the person confirmed, and what follows it. */
  confirmed: Confirmed
  ending: Unfinished
}

/** The rest of `confirmed`, taking an object that is there as created. */
const skipping = ({ problem }: Unfinished): Unfinished => ({
  end: "stopped",
  problem: {
    ...problem,
    applied: [...(problem.applied ?? []), ...(problem.unknown ? [problem.unknown] : [])],
    unknown: undefined,
  },
  lost: false,
})

/** Plans what is left again: the changes that are not done, or only the deletions that are left once
 * what owned their objects is gone. One that something else uses now is left out. */
function reviewAgain({ project, ask, plan, onApplied, hooks }: Confirmed, { problem }: Unfinished) {
  const { applied = [], failed } = problem
  const { title, service, changes } = ask
  const refused = failed?.dryRun ? failed.step : undefined
  const deletions =
    applied.length > 0 &&
    deletionsOf(plan.objects.filter((_, at) => at >= applied.length && at !== refused))
  if (deletions && deletions.length > 0) {
    fallback.open(project, { title, service, changes: deletions }, undefined, { onApplied, hooks })
    return
  }
  const kept = changesLeft(changes, plan.objects, applied.length)
  const where = hooks?.where
  fallback.open(
    project,
    { ...ask, changes: kept.flatMap((at) => changes[at] ?? []) },
    { ...plan, objects: plan.objects.slice(applied.length) },
    {
      onApplied,
      hooks: {
        ...hooks,
        where: where && ((at) => where({ ...at, change: kept[at.change] ?? at.change })),
      },
    },
  )
}

export function StoppedDialog({ stopped, onClose }: { stopped: Stopped; onClose: () => void }) {
  const t = useT()
  const { confirmed, ending } = stopped
  const { ask, plan } = confirmed
  const { problem } = ending
  const unknown = ending.end === "unknown"
  const notSent = unknown
    ? []
    : plan.objects
        .slice(problem.failed ? problem.failed.step + 1 : problem.applied?.length)
        .map(({ target }) => target)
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
            {unknown ? <Said>{t("effects.unknown")}</Said> : <WhyStopped ending={ending} />}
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
          <NextSteps stopped={stopped} skippable={notSent.length > 0} onClose={onClose} />
        </DialogFooter>
      </DialogContent>
    </Dialog>
  )
}

function NextSteps({
  stopped: { confirmed, ending },
  skippable,
  onClose,
}: {
  stopped: Stopped
  skippable: boolean
  onClose: () => void
}) {
  const t = useT()
  const { project, ask, plan } = confirmed
  const created = onlyCreates(ask.changes)
    ? cleanupOf(
        ending.problem.applied ?? [],
        plan.objects.map(({ target }) => target),
      )
    : []
  const next = nextOf(ending, plan.objects)
  const goOn = (from: Unfinished) => {
    onClose()
    void carryOut(confirmed, from)
  }
  return (
    <>
      {created.length > 0 ? (
        <Button
          variant="ghost"
          size="sm"
          onClick={() => {
            onClose()
            fallback.open(project, {
              title: t("create.cleanupTitle", created.length),
              changes: created,
            })
          }}
        >
          {t("create.deleteCreated", created.length)}
        </Button>
      ) : null}
      {next === "review" ? (
        <Button
          size="sm"
          onClick={() => {
            onClose()
            reviewAgain(confirmed, ending)
          }}
        >
          {t("plan.replan")}
        </Button>
      ) : next === "send" ? (
        <Button size="sm" onClick={() => goOn(ending)}>
          {t("effects.apply")}
        </Button>
      ) : skippable ? (
        <Button size="sm" onClick={() => goOn(skipping(ending))}>
          {t("effects.others")}
        </Button>
      ) : null}
    </>
  )
}

/** Why the apply stopped. When the object of a lost answer can't tell, that is all there is to say. */
function WhyStopped({ ending: { problem } }: { ending: Unfinished }) {
  const t = useT()
  const { unknown } = problem
  if (!unknown?.uid) return <Problem problem={problem} />
  return (
    <>
      <Said>
        {t(
          unknown.verb === "create" ? "effects.now.exists" : "effects.now.unsure",
          nameOf(t, unknown),
        )}
      </Said>
      <Effects problem={problem} />
    </>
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

function Said({ children }: { children: string }) {
  return (
    <Alert variant="warn" role="status">
      <WarningCircleIcon aria-hidden="true" />
      <AlertDescription>{children}</AlertDescription>
    </Alert>
  )
}
