// The services whose images have known vulnerabilities, for the component that scans them.
import { useQuery } from "@tanstack/react-query"
import { Link } from "@tanstack/react-router"

import type { Schemas } from "@/api/client"
import { clusterVulnerabilitiesQuery } from "@/api/queries"
import { Problem } from "@/components/problem"
import { FoldedRows, Section } from "@/components/section"
import { VulnerabilityCounts } from "@/components/vulnerability-counts"
import { useT } from "@/i18n"
import { serviceLink } from "@/lib/place"
import { occurring } from "@/model/vulnerabilities"

type Item = Schemas.TrivyWorkload

export function VulnerableServices() {
  const t = useT()
  const { data } = useQuery(clusterVulnerabilitiesQuery)
  if (!data) return null
  const { error, errors, items } = data
  // The component is installed, but its kinds are not served yet.
  if (error) return error.code === 404 ? null : <Problem error={error} />
  return (
    <>
      {errors.map((missed) => (
        <Problem key={missed.message} error={missed} />
      ))}
      {items.length > 0 ? (
        <Section id="vulnerable-services" title={t("vuln.services")}>
          <FoldedRows
            items={items}
            limit={10}
            keyOf={({ namespace, workload }) => `${namespace}/${workload.kind}/${workload.name}`}
          >
            {(item) => <ServiceRow item={item} />}
          </FoldedRows>
        </Section>
      ) : null}
    </>
  )
}

function ServiceRow({ item: { namespace, workload, vulnerabilities, secrets } }: { item: Item }) {
  const t = useT()
  const exposed = occurring(secrets).reduce((sum, severity) => sum + secrets[severity], 0)
  return (
    <Link
      {...serviceLink(namespace, workload)}
      className="flex min-h-14 flex-wrap items-center gap-x-4 gap-y-1 px-5 py-2.5 focus-inset type-body hover:bg-v2-surface-hover"
    >
      <span className="flex min-w-0 flex-1 flex-col gap-0.5" translate="no">
        <span className="truncate text-main">{workload.name}</span>
        <span className="truncate type-meta text-secondary">{namespace}</span>
      </span>
      <span className="flex flex-col gap-0.5 text-secondary">
        <VulnerabilityCounts counts={vulnerabilities} />
        {exposed > 0 ? <span>{t("vuln.secretCount", exposed)}</span> : null}
      </span>
    </Link>
  )
}
