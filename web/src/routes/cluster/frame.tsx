import { useQuery } from "@tanstack/react-query"
import { useNavigate } from "@tanstack/react-router"
import type { ReactNode } from "react"

import type { Schemas } from "@/api/client"
import { clusterQuery, upgradesQuery } from "@/api/queries/cluster"
import { OpenClusterKubectl } from "@/components/dock/open-in-terminal"
import { useClusterTools } from "@/components/open-terminal"
import { PageTabsList } from "@/components/page-tabs"
import { StatusPill } from "@/components/status"
import { UnreachableBanner, useReachability } from "@/components/unreachable"
import { Tabs, TabsTrigger } from "@zeabur-oss/design-system/components/tabs"
import { useT } from "@/i18n"
import { Forbidden } from "@/components/cluster-forbidden"
import { useUpgradeBadge } from "@/routes/cluster/upgrade"
import { ZeaburVersionBadges } from "@/components/zeabur-version"
import { PageHeader } from "@zeabur-oss/design-system/components/page-header"
import { PageColumn } from "@zeabur-oss/design-system/components/page-column"
import { resourceOf } from "@/lib/status"

const paths = {
  overview: "/cluster",
  events: "/cluster/events",
  disks: "/cluster/disks",
  backups: "/cluster/backups",
  security: "/cluster/security",
  components: "/cluster/components",
  settings: "/cluster/settings",
} as const

export type ClusterTab = keyof typeof paths

export function ClusterFrame({ tab, children }: { tab: ClusterTab; children: ReactNode }) {
  const t = useT()
  const navigate = useNavigate()
  return (
    <Tabs
      value={tab}
      onValueChange={(value) => void navigate({ to: paths[value as ClusterTab] })}
      variant="page"
      className="flex flex-col"
    >
      <header className="pt-6 md:pt-8">
        <PageColumn gap="sm">
          <Heading />
          <PageTabsList label={t("cluster.tabs")} ruled>
            <TabsTrigger value="overview">{t("cluster.overview")}</TabsTrigger>
            <TabsTrigger value="events">{t("clusterEvents.title")}</TabsTrigger>
            <TabsTrigger value="disks">{t("data.disks")}</TabsTrigger>
            <TabsTrigger value="backups">{t("cluster.backups")}</TabsTrigger>
            <TabsTrigger value="security">{t("findings.title")}</TabsTrigger>
            <TabsTrigger value="components">{t("settings.components")}</TabsTrigger>
            <TabsTrigger value="settings">{t("cluster.settings")}</TabsTrigger>
          </PageTabsList>
        </PageColumn>
      </header>
      <PageColumn gap="lg" className="mt-6 mb-12">
        <UnreachableBanner />
        {children}
      </PageColumn>
    </Tabs>
  )
}

function KubernetesVersion({
  kubernetesVersion: version,
  distribution,
}: Partial<Pick<Schemas.Cluster, "kubernetesVersion" | "distribution">>) {
  if (!version) return null
  return (
    <span className="type-mono" translate="no">
      {distribution && !version.includes(distribution) ? `${distribution} ${version}` : version}
    </span>
  )
}

function Heading() {
  const t = useT()
  const cluster = useQuery(clusterQuery)
  const { ready } = useClusterTools()
  const upgrades = useQuery(upgradesQuery)
  const badge = useUpgradeBadge(upgrades.data)
  const data = upgrades.data
  // Without readable Plans newer versions are unknown.
  const plansRefused = data?.errors?.some((e) => resourceOf(e) === "plans.upgrade.cattle.io")
  const name = useReachability().name
  return (
    <PageHeader title={t("cluster.title")} actions={<OpenClusterKubectl ready={ready} />}>
      <div className="flex min-h-5 min-w-0 flex-wrap items-center gap-x-4 gap-y-1 type-meta text-secondary">
        {name ? (
          <span className={cluster.data ? "font-medium text-main" : "font-medium"} translate="no">
            {name}
          </span>
        ) : null}
        <KubernetesVersion {...cluster.data} />
        {badge ? <StatusPill health={badge.health}>{badge.text}</StatusPill> : null}
        <ZeaburVersionBadges />
        {data?.patch ? <span>{t("cluster.patch", data.patch)}</span> : null}
        {data?.nextMinor ? <span>{t("cluster.nextMinor", data.nextMinor)}</span> : null}
      </div>
      {plansRefused ? (
        <Forbidden
          what={t("cluster.whatUpgrades")}
          missing={[{ group: "upgrade.cattle.io", resources: ["plans"], verbs: ["list"] }]}
          role="overview"
        />
      ) : null}
    </PageHeader>
  )
}
