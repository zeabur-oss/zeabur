// Cluster → Settings → Notifications: where node, runtime-security and system alerts go.
import { Notifications } from "@/components/notifications"
import { useT } from "@/i18n"
import { Section } from "@/routes/cluster/section"
import { SettingsFrame } from "@/routes/cluster/settings-frame"

export function NotificationsPage() {
  const t = useT()
  return (
    <SettingsFrame page="notifications">
      <Section
        id="cluster-notifications"
        title={t("notify.title")}
        description={t("notify.clusterIntro")}
      >
        <Notifications />
      </Section>
    </SettingsFrame>
  )
}
