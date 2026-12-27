import { Card } from "@zeabur-oss/design-system/components/card"
import { Section } from "@zeabur-oss/design-system/components/section"
import { usePages } from "@/components/gate"
import { Notifications } from "@/components/notifications"
import { useT } from "@/i18n"
import { ClusterName } from "@/routes/cluster/cluster-name"
import { NewServiceDomain } from "@/routes/cluster/domains"
import { ClusterFrame } from "@/routes/cluster/frame"
import { GitHubSettings } from "@/routes/cluster/github-app"
import { Certificates } from "@/routes/cluster/issuers"
import { MetricsStoreRow } from "@/routes/cluster/metrics-store"
import { KubectlAddress, PublicAddress } from "@/routes/cluster/public-addresses"
import { Anchor } from "@/routes/cluster/setting-row"
import { SignIn } from "@/routes/cluster/sign-in"

/** What an administrator decides once for everyone. */
export function ClusterSettingsPage() {
  const t = useT()
  const github = usePages(["githubApp"]).open
  const notifications = usePages(["notifications"]).open
  return (
    <ClusterFrame tab="settings">
      <ClusterName />
      <Section title={t("clusterSettings.addresses")}>
        <Card>
          <NewServiceDomain />
          <Certificates />
          <PublicAddress />
        </Card>
      </Section>
      {github ? <GitHubSettings /> : null}
      {notifications ? (
        <Anchor id="cluster-notifications">
          <Notifications title={t("clusterSettings.notify")} />
        </Anchor>
      ) : null}
      <SignIn />
      <Section title={t("projectSettings.advanced")}>
        <Card>
          <KubectlAddress />
          <MetricsStoreRow />
        </Card>
      </Section>
    </ClusterFrame>
  )
}
