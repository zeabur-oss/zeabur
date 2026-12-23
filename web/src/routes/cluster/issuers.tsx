// Cluster → Overview → Certificates: cert-manager's issuers, read only.
import { useQuery } from "@tanstack/react-query"
import { Link } from "@tanstack/react-router"

import type { Schemas } from "@/api/client"
import { clusterIssuersQuery } from "@/api/queries"
import { StatusPill } from "@/components/status"
import { DocsLink } from "@/components/docs-link"
import { Unusable } from "@/components/refused"
import { useT } from "@/i18n"
import { solverLabel } from "@/model/cluster-issuers"
import { Section } from "@/routes/cluster/section"
import { Badge } from "@zeabur-oss/design-system/components/badge"
import { buttonVariants } from "@zeabur-oss/design-system/components/button"
import { isNotInstalled } from "@/lib/status"

type Data = Schemas.ClusterIssuers

const readyWord = {
  ok: "ready",
  fail: "notReady",
  warn: "notReady",
  progress: "notReady",
  idle: "unknown",
} as const

const readyMessage = (issuer: Schemas.IssuerView) =>
  issuer.health === "ok" ? undefined : issuer.conditions.find((c) => c.type === "Ready")?.message

export function IssuersSection() {
  const t = useT()
  const issuers = useQuery(clusterIssuersQuery)
  const data = issuers.data
  if (!data || (data.error && !isNotInstalled(data.error))) return null
  const installed = !data.error
  const wildcard = data.issuers.find((i) => i.wildcards && i.health === "ok")
  return (
    <Section
      id="cluster-certificates"
      title={t("issuers.title")}
      count={installed ? data.issuers.length : undefined}
      description={
        !installed
          ? undefined
          : wildcard
            ? t("issuers.wildcardsBy", wildcard.name)
            : t("issuers.noWildcards")
      }
      action={
        installed && !wildcard ? (
          <DocsLink page="configure/domains" anchor={t("issuers.docsAnchor")}>
            {t("issuers.docs")}
          </DocsLink>
        ) : undefined
      }
    >
      {installed ? (
        <Installed data={data} />
      ) : (
        <p className="type-meta text-secondary">
          {t("issuers.notInstalled")}
          {t("common.gap")}
          <Link to="/cluster/components" className={buttonVariants({ variant: "link" })}>
            {t("issuers.install")}
          </Link>
        </p>
      )}
    </Section>
  )
}

function Installed({ data }: { data: Data }) {
  return (
    <>
      {data.issuers.length > 0 ? <List data={data} /> : null}
      <Unusable errors={[...data.errors, ...data.issuers.flatMap((i) => i.errors ?? [])]} />
    </>
  )
}

function List({ data }: { data: Data }) {
  const t = useT()
  return (
    <ul className="flex flex-col divide-y divide-v2-border rounded-xl border border-v2-border bg-card">
      {data.issuers.map((issuer) => (
        <li key={issuer.name} className="flex min-w-0 flex-col gap-1 px-5 py-3">
          <div className="flex min-w-0 flex-wrap items-center gap-x-2 gap-y-1">
            <span className="min-w-0 truncate type-mono font-medium" translate="no">
              {issuer.name}
            </span>
            <StatusPill health={issuer.health} size="sm">
              {t(`issuers.ready.${readyWord[issuer.health]}`)}
            </StatusPill>
            {issuer.name === data.default ? (
              <Badge variant="outline">{t("issuers.default")}</Badge>
            ) : null}
            {issuer.staging ? <Badge variant="warn">{t("issuers.staging")}</Badge> : null}
          </div>
          <p className="type-meta text-secondary">
            {issuer.solvers.length > 0 ? (
              <>
                <span translate="no">{issuer.solvers.map(solverLabel).join(", ")}</span>
                {t("common.sep")}
              </>
            ) : null}
            {issuer.wildcards ? t("issuers.wildcards") : t("issuers.noWildcard")}
          </p>
          {readyMessage(issuer) ? (
            <p className="type-meta break-words text-secondary">{readyMessage(issuer)}</p>
          ) : null}
        </li>
      ))}
    </ul>
  )
}
