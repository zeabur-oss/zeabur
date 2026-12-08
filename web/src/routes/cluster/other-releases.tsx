import type { Schemas } from "@/api/client"
import { StatusDot } from "@/components/status"
import { type Translate, useT } from "@/i18n"
import type { Health } from "@/model/service"
import { Section } from "@/routes/cluster/section"

const statuses = {
  deployed: "ok",
  failed: "fail",
  superseded: "idle",
  "pending-install": "progress",
  "pending-upgrade": "progress",
  "pending-rollback": "progress",
  uninstalling: "progress",
  unknown: "warn",
} as const satisfies Record<string, Health>

type Known = keyof typeof statuses

const isKnown = (status: string): status is Known => status in statuses

const statusWord = (t: Translate, status: string) =>
  isKnown(status) ? t(`components.otherReleases.status.${status}`) : status

/** The Helm releases Zeabur did not install, read-only: nothing here changes them. */
export function OtherReleases({ releases }: { releases: Schemas.HelmReleaseView[] }) {
  const t = useT()
  if (releases.length === 0) return null
  return (
    <Section id="other-releases" title={t("components.otherReleases.title")}>
      <p className="max-w-prose text-muted-foreground">{t("components.otherReleases.about")}</p>
      <div className="overflow-hidden rounded-lg border border-main bg-card">
        <table className="w-full text-left">
          <thead className="max-sm:sr-only">
            <tr className="border-b border-main type-meta text-muted-foreground">
              <th scope="col" className="px-4 py-2 font-normal sm:w-1/3">
                {t("components.otherReleases.release")}
              </th>
              <th scope="col" className="px-4 py-2 font-normal">
                {t("components.otherReleases.chart")}
              </th>
              <th scope="col" className="px-4 py-2 font-normal sm:w-1/6">
                {t("components.otherReleases.managedBy")}
              </th>
              <th scope="col" className="px-4 py-2 font-normal sm:w-1/6">
                {t("components.otherReleases.state")}
              </th>
            </tr>
          </thead>
          <tbody className="divide-y divide-main">
            {releases.map((release) => (
              <Row key={`${release.namespace}/${release.name}`} release={release} />
            ))}
          </tbody>
        </table>
      </div>
    </Section>
  )
}

function Row({ release }: { release: Schemas.HelmReleaseView }) {
  const t = useT()
  return (
    <tr className="align-top max-sm:flex max-sm:flex-col max-sm:gap-1 max-sm:px-4 max-sm:py-3">
      <th scope="row" className="type-body font-medium text-main sm:px-4 sm:py-3">
        <span translate="no">{release.name}</span>
        <span className="block type-meta font-normal text-muted-foreground" translate="no">
          {release.namespace}
        </span>
      </th>
      <td className="type-meta text-main sm:px-4 sm:py-3" translate="no">
        {release.chart ? `${release.chart} ${release.version ?? ""}`.trim() : "—"}
      </td>
      <td className="type-meta text-muted-foreground sm:px-4 sm:py-3" translate="no">
        {release.managedBy}
      </td>
      <td className="type-meta text-main sm:px-4 sm:py-3">
        <span className="flex items-start gap-2">
          <StatusDot
            health={isKnown(release.status) ? statuses[release.status] : "warn"}
            className="mt-1.5"
          />
          <span className="min-w-0">{statusWord(t, release.status)}</span>
        </span>
      </td>
    </tr>
  )
}
