import { CopyText } from "@/components/copy-text"
import { DocsLink } from "@/components/docs-link"
import { useGate, useGateReason } from "@/components/gate"
import { CardRow, CardRows, CardSection } from "@/components/store-detail"
import { useT } from "@/i18n"
import { outside, type Database } from "@/model/databases"

/** How to reach the database from the person's computer: `kubectl port-forward`, `kubectl get
 * secret` and the connection string on the local port. */
export function Outside({ project, database }: { project: string; database: Database }) {
  const t = useT()
  const reason = useGateReason()(useGate(project, "portForward"))
  const steps = outside(project, database)
  const row = (label: string, text: string) => (
    <CardRow key={label} label={label}>
      <span className="min-w-0 truncate type-mono" translate="no">
        {text}
      </span>
      <CopyText value={() => text} label={t("common.copy")} />
    </CardRow>
  )
  return (
    <CardSection id="db-outside" title={t("db.outside.title")}>
      <p className="type-meta text-muted-foreground">{t("db.outside.steps")}</p>
      <CardRows>
        {row(t("db.outside.forward"), steps.forward)}
        {steps.reads.map((r) =>
          row(t(r.label === "username" ? "db.outside.username" : "db.outside.password"), r.command),
        )}
        {row(t("db.uri"), steps.uri)}
      </CardRows>
      {reason ? (
        <p className="type-meta text-warn-strong">{t("db.outside.refused", reason)}</p>
      ) : null}
      <DocsLink page="deploy/from-outside">{t("db.outside.docs")}</DocsLink>
    </CardSection>
  )
}
