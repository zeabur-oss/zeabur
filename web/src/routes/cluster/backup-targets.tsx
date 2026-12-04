// Cluster → Backups: the targets of every project whose backups fail or cannot be read.
import { useQuery } from "@tanstack/react-query"
import { Link } from "@tanstack/react-router"

import { clusterBackupTargetsQuery } from "@/api/queries"
import { CoverageRow } from "@/components/backups"
import { Problem } from "@/components/problem"
import { useT } from "@/i18n"
import { Section } from "@/routes/cluster/section"

export function BackupTargets() {
  const t = useT()
  const targets = useQuery(clusterBackupTargetsQuery)
  if (targets.isError)
    return (
      <Section id="backup-targets" title={t("clusterBackups.targets.title")}>
        <Problem error={targets.error} what={t("clusterBackups.targets.what")} />
      </Section>
    )
  const data = targets.data
  if (!data || (data.projects.length === 0 && data.unread.length === 0)) return null
  return (
    <Section id="backup-targets" title={t("clusterBackups.targets.title")}>
      {data.projects.map((p) => (
        <div key={p.project} className="flex flex-col gap-1">
          <Link
            to="/projects/$project"
            params={{ project: p.project }}
            className="type-meta text-muted-foreground hover:underline"
            translate="no"
          >
            {p.project}
          </Link>
          <ul className="flex flex-col">
            {p.targets.map((c) => (
              <CoverageRow key={`${c.target.kind}:${c.target.name}`} coverage={c} />
            ))}
          </ul>
        </div>
      ))}
      {data.unread.length > 0 ? (
        <p className="type-meta text-muted-foreground" translate="no">
          {t("clusterBackups.targets.unread", data.unread.join(", "))}
        </p>
      ) : null}
    </Section>
  )
}
