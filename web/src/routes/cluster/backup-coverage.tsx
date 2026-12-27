// Cluster → Backups: which data is backed up by what, and whether that tool is there.
import {
  TableBody,
  TableCell,
  TableRow,
  TableHeader,
  TableHead,
  Table,
} from "@zeabur-oss/design-system/components/table"
import { Card } from "@zeabur-oss/design-system/components/card"
import { Section } from "@zeabur-oss/design-system/components/section"
import { useQuery } from "@tanstack/react-query"
import type { ReactNode } from "react"

import type { Schemas } from "@/api/client"
import { capabilitiesQuery } from "@/api/queries"
import { OpenComponentButton } from "@/components/component-installs"
import { StatusDot } from "@/components/status"
import { useT } from "@/i18n"
import { providerOf } from "@/model/cluster-backups"
import type { Health } from "@/model/service"
import { isNotInstalled, isRefused } from "@/lib/status"

export function BackupCoverage({ data }: { data?: Schemas.ClusterBackups }) {
  const t = useT()
  const unfinished = useUnfinished()
  const veleroProvider = providerOf(data?.providers, "velero")
  const velero =
    data && !isNotInstalled(data.error) && !unfinished(veleroProvider) ? data.verdict : undefined
  return (
    <div id="backup-coverage" className="scroll-mt-6">
      <Section id="backup-coverage-title" title={t("clusterBackups.coverage.title")}>
        <Card>
          <Table className="text-left">
            <TableHeader className="max-sm:sr-only">
              <TableRow>
                <TableHead className="whitespace-normal sm:w-1/5">
                  {t("clusterBackups.coverage.data")}
                </TableHead>
                <TableHead className="whitespace-normal">
                  {t("clusterBackups.coverage.method")}
                </TableHead>
                <TableHead className="whitespace-normal sm:w-1/4">
                  {t("clusterBackups.coverage.status")}
                </TableHead>
              </TableRow>
            </TableHeader>
            <TableBody>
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
            </TableBody>
          </Table>
        </Card>
      </Section>
    </div>
  )
}

function Row({ data, method, status }: { data: string; method: string; status: ReactNode }) {
  return (
    <TableRow className="align-top max-sm:flex max-sm:flex-col">
      <TableHead scope="row" className="whitespace-normal align-top">
        <span className="normal-case tracking-normal text-main">{data}</span>
      </TableHead>
      <TableCell className="whitespace-normal align-top">
        <span className="type-meta text-secondary">{method}</span>
      </TableCell>
      <TableCell className="whitespace-normal align-top">
        <span className="type-meta text-main">{status}</span>
      </TableCell>
    </TableRow>
  )
}

function Plain({ children }: { children: ReactNode }) {
  return <span className="text-secondary">{children}</span>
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
