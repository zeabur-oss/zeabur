// Cluster → Backups: which data is backed up by what, and whether that tool is there.
import { useQuery } from "@tanstack/react-query"
import type { ReactNode } from "react"

import type { Schemas } from "@/api/client"
import { capabilitiesQuery } from "@/api/queries"
import { OpenComponentButton } from "@/components/component-installs"
import { StatusDot } from "@/components/status"
import { useT } from "@/i18n"
import { providerOf } from "@/model/cluster-backups"
import type { Health } from "@/model/service"
import { Section } from "@/routes/cluster/section"
import { isNotInstalled, isRefused } from "@/lib/status"

export function BackupCoverage({ data }: { data?: Schemas.ClusterBackups }) {
  const t = useT()
  const unfinished = useUnfinished()
  const veleroProvider = providerOf(data?.providers, "velero")
  const velero =
    data && !isNotInstalled(data.error) && !unfinished(veleroProvider) ? data.verdict : undefined
  return (
    <Section id="backup-coverage" title={t("clusterBackups.coverage.title")}>
      <div className="overflow-hidden rounded-xl border border-v2-border bg-card">
        <table className="w-full text-left">
          <thead className="max-sm:sr-only">
            <tr className="border-b border-v2-border type-meta text-muted-foreground">
              <th scope="col" className="px-5 py-2 font-normal sm:w-1/5">
                {t("clusterBackups.coverage.data")}
              </th>
              <th scope="col" className="px-5 py-2 font-normal">
                {t("clusterBackups.coverage.method")}
              </th>
              <th scope="col" className="px-5 py-2 font-normal sm:w-1/4">
                {t("clusterBackups.coverage.status")}
              </th>
            </tr>
          </thead>
          <tbody className="divide-y divide-v2-border">
            <Row
              data={t("clusterBackups.coverage.databases")}
              method={t("clusterBackups.coverage.databasesMethod")}
              status={<Plain>{t("clusterBackups.coverage.perDatabase")}</Plain>}
            />
            <Row
              data={t("clusterBackups.coverage.volumes")}
              method={t("clusterBackups.coverage.volumesMethod")}
              status={<Tool provider={providerOf(data?.providers, "k8up")} />}
            />
            <Row
              data={t("clusterBackups.coverage.project")}
              method={t("clusterBackups.coverage.projectMethod")}
              status={
                velero ? (
                  <Dot health={velero.health}>
                    {t(`clusterBackups.verdict.${velero.state as "ok"}`)}
                  </Dot>
                ) : (
                  <Tool provider={veleroProvider} />
                )
              }
            />
          </tbody>
        </table>
      </div>
    </Section>
  )
}

function Row({ data, method, status }: { data: string; method: string; status: ReactNode }) {
  return (
    <tr className="align-top max-sm:flex max-sm:flex-col max-sm:gap-1 max-sm:px-5 max-sm:py-3">
      <th scope="row" className="type-body font-medium text-main sm:px-5 sm:py-3">
        {data}
      </th>
      <td className="type-meta text-muted-foreground sm:px-5 sm:py-3">{method}</td>
      <td className="type-meta text-main sm:px-5 sm:py-3">{status}</td>
    </tr>
  )
}

function Plain({ children }: { children: ReactNode }) {
  return <span className="text-muted-foreground">{children}</span>
}

function Dot({ health, children }: { health: Health; children: ReactNode }) {
  return (
    <span className="flex items-start gap-2">
      <StatusDot health={health} className="mt-1.5" />
      <span className="min-w-0">{children}</span>
    </span>
  )
}

/** Whether Zeabur has not started every step of the component that provides it: its API can be
 * served while a later step is missing. Unknown when the person may not read the components. */
function useUnfinished() {
  const installations = useQuery(capabilitiesQuery).data?.items.flatMap((c) => c.installations)
  return (provider?: Schemas.BackupProvider) =>
    installations?.some(
      (i) => i.component === provider?.component?.id && (i.unstarted?.length ?? 0) > 0,
    ) ?? false
}

function Tool({ provider }: { provider?: Schemas.BackupProvider }) {
  const unfinished = useUnfinished()
  const t = useT()
  const component = provider?.component
  if (!component || isRefused(provider.error)) return <Plain>—</Plain>
  if (unfinished(provider))
    return (
      <Dot health="warn">
        <OpenComponentButton id={component.id} className="underline underline-offset-2">
          {t("clusterBackups.coverage.unfinished", component.name)}
        </OpenComponentButton>
      </Dot>
    )
  if (!provider.error)
    return <Dot health="ok">{t("clusterBackups.coverage.installed", component.name)}</Dot>
  return (
    <Dot health="idle">
      <OpenComponentButton id={component.id} className="underline underline-offset-2">
        {t("clusterBackups.coverage.install", component.name)}
      </OpenComponentButton>
    </Dot>
  )
}
