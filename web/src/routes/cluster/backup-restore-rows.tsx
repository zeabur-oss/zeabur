// How far each project restore is, and what is left to do after it.
import { useQuery } from "@tanstack/react-query"
import { Link } from "@tanstack/react-router"
import { useState } from "react"

import type { Schemas } from "@/api/client"
import { configMapsQuery, objectsQuery, revealSecret } from "@/api/queries"
import { useTargets } from "@/components/connect"
import { GateTip, useGate, type Gate } from "@/components/gate"
import { ListRow } from "@/components/list-row"
import { usePlanner } from "@/components/plan/planner"
import { Problem } from "@/components/problem"
import { HideButton, RestoreRows, useShownRestores } from "@/components/restore-rows"
import { useI18n, useT } from "@/i18n"
import { formatDayTime } from "@/lib/format"
import { listItems, reasonOf } from "@/lib/status"
import { takenAt } from "@/model/cluster-backups"
import { afterRestore, ownSecrets, rewriteChanges } from "@/model/restore-copy"
import type { OnPlan } from "@/routes/cluster/backup-plan"
import { Button, buttonVariants } from "@zeabur-oss/design-system/components/button"

type Restore = Schemas.VeleroRestore

/** A restore of a project; one of only its domains is in the history alone. */
const ofProject = (r: Restore) => !!r.namespaces[0] && !(r.resources?.length ?? 0)

export function ProjectRestores({
  data,
  gate,
  onPlan,
}: {
  data: Schemas.ClusterBackups
  gate: Gate
  onPlan: OnPlan
}) {
  const restores = (listItems(data.restores) ?? []).filter(ofProject)
  const { shown, hide } = useShownRestores(restores, (r) => `velero/${data.namespace}/${r.name}`)
  return (
    <RestoreRows>
      {shown.map((restore) => (
        <RestoreOf
          key={restore.name}
          restore={restore}
          backup={listItems(data.backups)?.find((b) => b.name === restore.backup)}
          gate={gate}
          onPlan={onPlan}
          onHide={() => hide(restore)}
        />
      ))}
    </RestoreRows>
  )
}

interface RestoreProps {
  restore: Restore
  backup: Schemas.VeleroBackup | undefined
  gate: Gate
  onPlan: OnPlan
  onHide: () => void
}

function useFrom(backup: Schemas.VeleroBackup | undefined) {
  const { t, locale } = useI18n()
  const at = backup && takenAt(backup)
  return at ? t("restore.dataFrom", formatDayTime(at, locale)) : undefined
}

function RestoreOf(props: RestoreProps) {
  const { outcome } = props.restore
  if (outcome === "failed") return <Failed {...props} />
  if (outcome === "succeeded" || outcome === "partiallyFailed") return <Done {...props} />
  return <Running {...props} />
}

const projectOf = (restore: Restore) => restore.into ?? restore.namespaces[0] ?? ""

function Running({ restore, backup }: RestoreProps) {
  const t = useT()
  const from = useFrom(backup)
  return (
    <ListRow
      tone={restore.outcome === "running" ? "progress" : "idle"}
      title={t("clusterBackups.done.running", projectOf(restore))}
      sub={[from, t("restore.mayLeave")].filter(Boolean).join(t("common.sep"))}
    />
  )
}

function Failed({ restore, backup, onHide }: RestoreProps) {
  const t = useT()
  const from = useFrom(backup)
  return (
    <ListRow
      tone="fail"
      title={t("clusterBackups.done.failed", projectOf(restore))}
      sub={restore.reason ?? (restore.error ? reasonOf(restore.error) : from)}
    >
      <HideButton onHide={onHide} />
    </ListRow>
  )
}

function Done({ restore, backup, gate, onPlan, onHide }: RestoreProps) {
  const t = useT()
  const from = useFrom(backup)
  const project = projectOf(restore)
  const whole = restore.outcome === "succeeded"
  return (
    <>
      <ListRow
        tone={whole ? "ok" : "warn"}
        title={t("clusterBackups.done.title", project)}
        sub={[from, whole ? "" : t("clusterBackups.done.partial")]
          .filter(Boolean)
          .join(t("common.sep"))}
      >
        <HideButton onHide={onHide} />
        <Link
          to="/projects/$project"
          params={{ project }}
          className={buttonVariants({ size: "sm", variant: "secondary" })}
        >
          {t("clusterBackups.openCopy")}
        </Link>
      </ListRow>
      <Left restore={restore} gate={gate} onPlan={onPlan} />
    </>
  )
}

/** The addresses, scheduled jobs and domains a restore leaves to the person. */
function Left({ restore, gate, onPlan }: { restore: Restore; gate: Gate; onPlan: OnPlan }) {
  const t = useT()
  const next = afterRestore(restore)
  if (!next) return null
  const source = next.rewrite?.source
  return (
    <>
      {next.rewrite ? (
        <ListRow
          tone="idle"
          title={t("clusterBackups.done.variables", next.rewrite.source)}
          sub={t("clusterBackups.done.variablesBody")}
        >
          <Rewrite source={next.rewrite.source} into={next.rewrite.into} />
        </ListRow>
      ) : null}
      {next.rewrite ? (
        <ListRow
          tone="idle"
          title={t("clusterBackups.done.cron")}
          sub={t("clusterBackups.done.cronBody")}
        />
      ) : null}
      <ListRow
        tone="idle"
        title={
          source ? t("clusterBackups.done.domains", source) : t("clusterBackups.done.domainsGone")
        }
        sub={t(source ? "clusterBackups.done.domainsBody" : "clusterBackups.done.domainsGoneBody")}
      >
        <GateTip gate={gate}>
          <Button
            size="sm"
            variant="secondary"
            data-testid="attach-domains"
            onClick={() =>
              onPlan(
                next.attach,
                t("clusterBackups.attach.title", next.project),
                t("clusterBackups.attach.action"),
              )
            }
          >
            {t("clusterBackups.attach.action")}
          </Button>
        </GateTip>
      </ListRow>
    </>
  )
}

/** Rewrites the addresses of the original in the copy: a plan of the copy, which reads its
 * Secrets' values only now, because the person asked. */
function Rewrite({ source, into }: { source: string; into: string }) {
  const t = useT()
  const planner = usePlanner(into)
  const gate = useGate(into, "changeServices")
  const targets = useTargets(into)
  const configMaps = useQuery(configMapsQuery(into)).data
  const secrets = useQuery(objectsQuery(into, { kinds: ["core/secrets"] })).data
  const [problem, setProblem] = useState<unknown>(undefined)
  const [busy, setBusy] = useState(false)
  const plan = async () => {
    setBusy(true)
    setProblem(undefined)
    try {
      const names = ownSecrets(
        (secrets?.items ?? []).filter((k) => k.resource === "secrets").flatMap((k) => k.items),
      )
      const revealed = await Promise.all(
        names.map(async (name) => ({ name, data: await revealSecret(into, name) })),
      )
      const changes = rewriteChanges(
        source,
        into,
        targets,
        (configMaps?.items ?? []).map((c) => ({ name: c.origin.name, data: c.data })),
        revealed,
      )
      if (changes.length === 0) {
        setProblem(t("clusterBackups.rewrite.none", source))
        return
      }
      planner.plan({
        title: t("clusterBackups.rewrite.title", into),
        changes,
        notes: [t("clusterBackups.rewrite.note", source, into)],
      })
    } catch (failure) {
      setProblem(failure)
    } finally {
      setBusy(false)
    }
  }
  return (
    <>
      <GateTip gate={gate}>
        <Button size="sm" variant="secondary" disabled={busy} onClick={() => void plan()}>
          {t("clusterBackups.rewrite.action")}
        </Button>
      </GateTip>
      {typeof problem === "string" ? (
        <p className="basis-full type-meta text-muted-foreground">{problem}</p>
      ) : problem ? (
        <Problem error={problem} />
      ) : null}
      {planner.dialog}
    </>
  )
}
