// Cluster → Backups: the targets of every project whose backups fail or cannot be read.
import { useQuery } from "@tanstack/react-query"
import { Link } from "@tanstack/react-router"

import { clusterBackupTargetsQuery } from "@/api/queries"
import type { Schemas } from "@/api/client"
import { CoverageName, CoverageState } from "@/components/backups"
import { Problem } from "@/components/problem"
import { FoldedRows, Sheet } from "@/components/section"
import { useT } from "@/i18n"
import { Section } from "@/routes/cluster/section"

const TARGETS_SHOWN = 5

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
  if (!data || data.projects.length === 0) return null
  const rows = data.projects.flatMap((p) =>
    p.targets.map((coverage) => ({ project: p.project, coverage })),
  )
  const unread = data.projects.filter((p) => p.errors.length > 0)
  return (
    <Section
      id="backup-targets"
      title={t("clusterBackups.targets.title")}
      count={rows.length > 0 ? rows.length : undefined}
    >
      <Sheet>
        <FoldedRows
          items={rows}
          limit={TARGETS_SHOWN}
          keyOf={({ project, coverage: { target } }) => `${project}/${target.kind}:${target.name}`}
        >
          {(row) => <TargetRow {...row} />}
        </FoldedRows>
        {unread.length > 0 ? (
          <ul className="px-5 py-3 type-meta text-secondary" translate="no">
            {unread.map((p) => (
              <li key={p.project}>{t("clusterBackups.targets.unread", p.project)}</li>
            ))}
          </ul>
        ) : null}
      </Sheet>
    </Section>
  )
}

function TargetRow({ project, coverage }: { project: string; coverage: Schemas.BackupCoverage }) {
  return (
    <div className="flex min-h-13 flex-wrap items-center gap-x-4 gap-y-1 px-5 py-2.5">
      <div className="flex min-w-0 flex-1 flex-col gap-0.5">
        <Link
          to="/projects/$project"
          params={{ project }}
          className="self-start truncate text-sm font-medium text-main hover:underline"
          translate="no"
        >
          {project}
        </Link>
        <span className="truncate type-meta text-secondary">
          <CoverageName coverage={coverage} />
        </span>
      </div>
      <CoverageState coverage={coverage} />
    </div>
  )
}
