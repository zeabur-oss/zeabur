// Who signs the certificates of the cluster's addresses: cert-manager's issuers, read only.
import { useQuery } from "@tanstack/react-query"
import { Link } from "@tanstack/react-router"

import type { Schemas } from "@/api/client"
import { clusterIssuersQuery } from "@/api/queries/settings"
import { DocsLink } from "@/components/docs-link"
import { GroupRow } from "@/components/group"
import { FormDrawer } from "@/components/plan/plan-drawer"
import { Unusable } from "@/components/refused"
import { StatusDot } from "@/components/status"
import { useT, type Translate } from "@/i18n"
import { isNotInstalled, isRefused } from "@/lib/status"
import { solverLabel } from "@/model/cluster-issuers"
import { SettingLine, useUnread } from "@/routes/cluster/setting-row"
import { Badge } from "@zeabur-oss/design-system/components/badge"
import { Button, buttonVariants } from "@zeabur-oss/design-system/components/button"
import { Card } from "@zeabur-oss/design-system/components/card"

type Data = Schemas.ClusterIssuers
type Issuer = Schemas.IssuerView

const failing = (issuer: Issuer) => issuer.health === "fail" || issuer.health === "warn"

/** Who signs now, or the first issuer that cannot. */
function stateOf(t: Translate, data: Data): { text: string; health?: Schemas.Health } {
  if (data.issuers.length === 0) return { text: t("clusterSettings.https.none"), health: "warn" }
  const usual = data.issuers.find((i) => i.name === data.default)
  const off = [...(usual ? [usual] : []), ...data.issuers].find(failing)
  if (off) return { text: t("clusterSettings.https.off", off.name), health: "warn" }
  return {
    text: usual ? t("clusterSettings.https.by", usual.name) : t("clusterSettings.https.choose"),
  }
}

export function Certificates() {
  const t = useT()
  const query = useQuery(clusterIssuersQuery)
  const failed = useUnread()(query)
  const data = query.data
  const title = t("clusterSettings.https")
  const id = "cluster-certificates"
  if (data && isNotInstalled(data.error))
    return (
      <SettingLine
        id={id}
        title={title}
        now={t("clusterSettings.https.notInstalled")}
        health="warn"
      >
        <Link
          to="/cluster/components"
          className={buttonVariants({ size: "sm", variant: "outline" })}
        >
          {t("issuers.install")}
        </Link>
      </SettingLine>
    )
  const unread = data?.error
    ? t(isRefused(data.error) ? "clusterSettings.unreadRights" : "clusterSettings.unread")
    : failed
  if (!data && !unread) return null
  const now: { text?: string; health?: Schemas.Health } =
    data && !unread ? stateOf(t, data) : { text: unread }
  return (
    <SettingLine
      id={id}
      title={title}
      now={now.text}
      health={now.health}
      button={t("clusterSettings.view")}
      drawer={data && !unread ? (close) => <Issuers data={data} onClose={close} /> : undefined}
    />
  )
}

function Issuers({ data, onClose }: { data: Data; onClose: () => void }) {
  const t = useT()
  const wildcards = data.issuers.some((i) => i.wildcards && i.health === "ok")
  return (
    <FormDrawer
      title={t("clusterSettings.https")}
      onClose={onClose}
      footer={
        <Button size="sm" variant="outline" onClick={onClose}>
          {t("common.close")}
        </Button>
      }
    >
      <div className="flex flex-col gap-4">
        {data.issuers.length > 0 ? (
          <Card variant="list">
            {data.issuers.map((issuer) => (
              <IssuerRow key={issuer.name} issuer={issuer} usual={issuer.name === data.default} />
            ))}
          </Card>
        ) : null}
        <Unusable errors={[...data.errors, ...data.issuers.flatMap((i) => i.errors ?? [])]} />
        {wildcards ? null : (
          <div className="flex flex-col items-start gap-2 text-sm">
            <p className="text-secondary">{t("issuers.noWildcards")}</p>
            <DocsLink page="configure/domains" anchor={t("issuers.docsAnchor")}>
              {t("issuers.docs")}
            </DocsLink>
          </div>
        )}
      </div>
    </FormDrawer>
  )
}

function IssuerRow({ issuer, usual }: { issuer: Issuer; usual: boolean }) {
  const t = useT()
  const ready = issuer.conditions.find((c) => c.type === "Ready")
  const solvers = issuer.solvers.map(solverLabel).join(", ")
  const signs = issuer.wildcards ? t("issuers.wildcards") : t("issuers.noWildcard")
  return (
    <GroupRow
      lead={<StatusDot health={issuer.health} />}
      title={
        <span className="flex flex-wrap items-center gap-2">
          <span translate="no">{issuer.name}</span>
          {usual ? (
            <Badge size="sm" variant="outline">
              {t("issuers.default")}
            </Badge>
          ) : null}
          {issuer.staging ? (
            <Badge size="sm" variant="warn">
              {t("issuers.staging")}
            </Badge>
          ) : null}
        </span>
      }
      sub={
        <span className="wrap-anywhere">
          {solvers ? `${signs}${t("common.sep")}${solvers}` : signs}
          {issuer.health !== "ok" && ready?.message ? (
            <span className="mt-0.5 block" lang="en" translate="no">
              {ready.message}
            </span>
          ) : null}
        </span>
      }
    />
  )
}
