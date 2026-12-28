// How far each project restore is, and what is left to do after it.
import { Link } from "@tanstack/react-router"

import type { Schemas } from "@/api/client"
import { GateTip, type Gate } from "@/components/gate"
import { ListRow } from "@/components/list-row"
import { HideButton, RestoreRows, useShownRestores } from "@/components/restore-rows"
import { useI18n, useT } from "@/i18n"
import { formatDayTime } from "@/lib/format"
import { listItems, reasonOf } from "@/lib/status"
import { takenAt } from "@/model/cluster-backups"
import { afterRestore } from "@/model/restore-copy"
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
      title={
        restore.outcome === "unknown"
          ? t("clusterBackups.history.unknown")
          : t("clusterBackups.done.running", projectOf(restore))
      }
      sub={[
        from,
        restore.outcome === "unknown"
          ? (restore.reason ?? (restore.error && reasonOf(restore.error)))
          : t("restore.mayLeave"),
      ]
        .filter(Boolean)
        .join(t("common.sep"))}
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
        title={
          whole
            ? t("clusterBackups.done.title", project)
            : t("clusterBackups.done.incomplete", project)
        }
        sub={[from, whole ? "" : restore.reason].filter(Boolean).join(t("common.sep"))}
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
      {whole ? <Left restore={restore} gate={gate} onPlan={onPlan} /> : null}
    </>
  )
}

/** What a restore leaves to the person: the paused jobs of a copy, and the domains. */
function Left({ restore, gate, onPlan }: { restore: Restore; gate: Gate; onPlan: OnPlan }) {
  const t = useT()
  const next = afterRestore(restore)
  if (!next) return null
  if ("copyOf" in next)
    return (
      <>
        <ListRow
          tone="idle"
          title={t("clusterBackups.done.cron")}
          sub={t("clusterBackups.done.cronBody")}
        />
        <ListRow
          tone="idle"
          title={t("clusterBackups.done.domains", next.copyOf)}
          sub={t("clusterBackups.done.domainsBody", projectOf(restore))}
        >
          <Link
            to="/projects/$project"
            params={{ project: next.copyOf }}
            className={buttonVariants({ size: "sm", variant: "secondary" })}
          >
            {t("clusterBackups.openOriginal")}
          </Link>
        </ListRow>
      </>
    )
  const { attach } = next
  return (
    <ListRow
      tone="idle"
      title={t("clusterBackups.done.domainsGone")}
      sub={t("clusterBackups.done.domainsGoneBody")}
    >
      <GateTip gate={gate}>
        <Button
          size="sm"
          variant="secondary"
          data-testid="attach-domains"
          onClick={() =>
            onPlan(
              attach,
              t("clusterBackups.attach.title", attach.namespace),
              t("clusterBackups.attach.action"),
            )
          }
        >
          {t("clusterBackups.attach.action")}
        </Button>
      </GateTip>
    </ListRow>
  )
}
