import { CopyButton } from "@/components/bits"
import { DocsLink } from "@/components/docs-link"
import { useGate, useGateReason } from "@/components/gate"
import { FactValue, OverviewFact } from "@/components/overview-card"
import { Mono } from "@/components/store-detail"
import { useT } from "@/i18n"
import { outside, type Database } from "@/model/databases"
import { Group } from "@/routes/service/group"

/** How to reach the database from the person's computer: `kubectl port-forward`, `kubectl get
 * secret` and the connection string on the local port. */
export function Outside({ project, database }: { project: string; database: Database }) {
  const t = useT()
  const reason = useGateReason()(useGate(project, "portForward"))
  const steps = outside(project, database)
  const row = (label: string, text: string) => (
    <OverviewFact key={label} label={label} wide>
      <FactValue>
        <Mono text={text} />
        <CopyButton value={text} of={label} />
      </FactValue>
    </OverviewFact>
  )
  return (
    <Group id="db-outside" title={t("db.outside.title")}>
      <p className="px-5 py-3 text-xs text-secondary">{t("db.outside.steps")}</p>
      <dl className="divide-y divide-main">
        {row(t("db.outside.forward"), steps.forward)}
        {steps.reads.map((r) =>
          row(t(r.label === "username" ? "db.outside.username" : "db.outside.password"), r.command),
        )}
        {row(t("db.uri"), steps.uri)}
      </dl>
      {reason ? (
        <p className="px-5 py-3 text-xs text-warn-strong">{t("db.outside.refused", reason)}</p>
      ) : null}
      <div className="px-5 py-3">
        <DocsLink page="deploy/from-outside">{t("db.outside.docs")}</DocsLink>
      </div>
    </Group>
  )
}
