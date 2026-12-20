// A component Job's progress: a bar, each release's steps with the last output of the one that
// runs, the objects it waits for, the fields other tools own when it stopped on them, and its raw
// log behind a button.
import type { Schemas } from "@/api/client"
import { RawLog } from "@/components/raw-log"
import { StatusPill } from "@/components/status"
import { useT } from "@/i18n"
import { kindName } from "@/i18n/kind-name"
import { jobShare, jobSteps } from "@/model/component-jobs"
import { Alert, AlertDescription } from "@zeabur-oss/design-system/components/alert"
import { Meter } from "@zeabur-oss/design-system/components/meter"

/** The namespace of every component Job, as the Helm chart makes it. */
const NAMESPACE = "zeabur-components"

const health = { pending: "idle", running: "progress", done: "ok", failed: "fail" } as const

/** More objects than this are counted behind a toggle. */
const FEW = 7

export function JobProgress({ job }: { job: Schemas.ComponentJob }) {
  const t = useT()
  const { done, total } = jobSteps(job)
  const label =
    job.state === "succeeded"
      ? t("components.installDone")
      : t("components.progress", Math.min(done + 1, total), total)
  return (
    <div className="flex flex-col gap-5">
      {job.state === "succeeded" ? (
        <Alert variant="info" role="status">
          <AlertDescription>{t("components.job.done")}</AlertDescription>
        </Alert>
      ) : null}
      <div className="flex flex-col gap-2">
        <p className="type-meta text-muted-foreground tabular-nums" role="status">
          {label}
        </p>
        <Meter value={jobShare(job)} tone={job.state === "failed" ? "over" : "ok"} label={label} />
        {job.blockedBy && job.state === "running" ? (
          <p className="type-meta text-pretty text-muted-foreground">
            {t("components.job.after", componentOf(job.blockedBy))}
          </p>
        ) : null}
      </div>
      {job.outcome?.result === "blocked" ? (
        <Alert variant="destructive">
          <AlertDescription>
            {t("components.job.blocked", componentOf(job.outcome.job))}{" "}
            <span lang="en" translate="no">
              {job.outcome.message}
            </span>
          </AlertDescription>
        </Alert>
      ) : null}
      <ol className="flex flex-col">
        {job.releases.map((release) => (
          <Release
            key={release.name}
            release={release}
            conflicts={
              job.outcome?.result === "conflicts" && job.outcome.release === release.name
                ? job.outcome.conflicts
                : []
            }
          />
        ))}
      </ol>
      {job.pod ? <RawLog project={NAMESPACE} pod={job.pod} containers={["job"]} /> : null}
    </div>
  )
}

const componentOf = (job: string) => job.replace(/^component-/, "")

function Release({
  release,
  conflicts,
}: {
  release: Schemas.JobRelease
  conflicts: Schemas.JobConflict[]
}) {
  return (
    <li className="flex flex-col gap-2 border-t border-rule py-3 first:border-t-0">
      <span className="font-medium" translate="no">
        {release.name}
      </span>
      <ol className="flex flex-col gap-1.5">
        {release.steps.map((step) => (
          <Step key={step.step} step={step} />
        ))}
      </ol>
      <Objects objects={release.objects} />
      <Conflicts conflicts={conflicts} />
    </li>
  )
}

function Step({ step }: { step: Schemas.JobStep }) {
  const t = useT()
  return (
    <li className="flex flex-col gap-1">
      <div className="flex items-center gap-3">
        <span className="min-w-0 flex-1 text-sm">{t(`components.job.${step.step}`)}</span>
        <StatusPill health={health[step.state]} size="sm">
          {t(`components.job.state.${step.state}`)}
        </StatusPill>
      </div>
      {step.state === "running" && step.output.length > 0 ? (
        <pre
          className="max-h-32 overflow-auto rounded-lg bg-muted p-2 font-mono text-xs leading-5"
          lang="en"
          translate="no"
        >
          {step.output.join("\n")}
        </pre>
      ) : null}
      {step.error ? (
        <p className="type-meta text-pretty break-words text-destructive" lang="en" translate="no">
          {step.error}
        </p>
      ) : null}
    </li>
  )
}

/** The objects that are not ready yet, each with why, then the rest: listed when few, counted
 * behind a toggle when many or when some still wait. */
function Objects({ objects }: { objects: Schemas.JobObject[] }) {
  const t = useT()
  if (objects.length === 0) return null
  const waiting = objects.filter((o) => o.waiting)
  const rest = objects.filter((o) => !o.waiting)
  const folded = rest.length > FEW || (waiting.length > 0 && rest.length > 0)
  return (
    <div className="flex flex-col gap-1">
      <ObjectList objects={waiting} />
      {folded ? (
        <details>
          <summary className="cursor-pointer type-meta text-muted-foreground">
            {t("components.job.objects", rest.length)}
          </summary>
          <ObjectList objects={rest} className="mt-1" />
        </details>
      ) : (
        <ObjectList objects={rest} />
      )}
    </div>
  )
}

function ObjectList({ objects, className }: { objects: Schemas.JobObject[]; className?: string }) {
  const t = useT()
  if (objects.length === 0) return null
  return (
    <ul className={className ? `flex flex-col gap-1 ${className}` : "flex flex-col gap-1"}>
      {objects.map((object) => (
        <li
          key={`${object.apiVersion}/${object.kind}/${object.namespace ?? ""}/${object.name}`}
          className="flex flex-col text-sm"
        >
          <span>
            <span>{kindName(t, object.kind)}</span>{" "}
            <span className="font-mono break-all" translate="no">
              {object.name}
            </span>
            {object.namespace ? (
              <span className="ml-2 type-meta text-muted-foreground" translate="no">
                {object.namespace}
              </span>
            ) : null}
          </span>
          {object.waiting ? (
            <span className="type-meta text-pretty text-muted-foreground" lang="en" translate="no">
              {object.waiting}
            </span>
          ) : null}
        </li>
      ))}
    </ul>
  )
}

/** The fields other field managers own that stopped the Job, by object. */
function Conflicts({ conflicts }: { conflicts: Schemas.JobConflict[] }) {
  const t = useT()
  if (conflicts.length === 0) return null
  const objects = new Map<string, { object: Schemas.JobObject; fields: Schemas.JobConflict[] }>()
  for (const c of conflicts) {
    const key = `${c.object.kind}/${c.object.namespace ?? ""}/${c.object.name}`
    const fields = objects.get(key)?.fields ?? []
    objects.set(key, { object: c.object, fields: [...fields, c] })
  }
  return (
    <div className="flex flex-col gap-2">
      <p className="type-meta text-pretty text-muted-foreground">{t("components.job.conflicts")}</p>
      <ul className="flex flex-col gap-2">
        {[...objects].map(([key, { object, fields }]) => {
          return (
            <li key={key} className="flex flex-col gap-1 text-sm">
              <span>
                <span>{kindName(t, object.kind)}</span>{" "}
                <span className="font-mono break-all" translate="no">
                  {object.name}
                </span>
                {object.namespace ? (
                  <span className="ml-2 type-meta text-muted-foreground" translate="no">
                    {object.namespace}
                  </span>
                ) : null}
              </span>
              <ul className="flex flex-col gap-0.5">
                {fields.map((c) => (
                  <li key={`${c.field}/${c.manager}`} className="type-meta">
                    <span className="font-mono break-all" translate="no">
                      {c.field}
                    </span>{" "}
                    <span className="text-muted-foreground">
                      {t("components.conflictOwner", c.manager)}
                    </span>
                  </li>
                ))}
              </ul>
            </li>
          )
        })}
      </ul>
    </div>
  )
}
