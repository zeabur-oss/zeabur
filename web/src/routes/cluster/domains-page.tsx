// Cluster → Settings → Domains: the domains new services get, the addresses people reach the
// cluster at, and what issues the certificates.
import { DomainsSection } from "@/routes/cluster/domains"
import { IssuersSection } from "@/routes/cluster/issuers"
import { PublicAddressesSection } from "@/routes/cluster/public-addresses"
import { SettingsFrame } from "@/routes/cluster/settings-frame"

export function DomainsPage() {
  return (
    <SettingsFrame page="domains">
      <DomainsSection />
      <PublicAddressesSection />
      <IssuersSection />
    </SettingsFrame>
  )
}
