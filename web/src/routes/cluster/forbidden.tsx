import { useQuery } from "@tanstack/react-query"
import CheckIcon from "~icons/ph/check"
import CopyIcon from "~icons/ph/copy"
import WarningIcon from "~icons/ph/warning"

import { shownData, isStatus, isUnreachable, toProblem, type Schemas } from "@/api/client"
import { clusterRoleQuery } from "@/api/queries"
import { Problem } from "@/components/problem"
import { permission, Refused, RefusedPage } from "@/components/refused"
import { NotRead } from "@/components/unreachable"
import { Button } from "@zeabur-oss/design-system/components/button"
import { useT } from "@/i18n"
import { useCopied } from "@/lib/copy"

export function Forbidden({
  what,
  missing,
  role,
  error,
  page,
  framed,
}: {
  /** None for a part the answer marked `unreadable`. */
  error?: unknown
  what: string
  /** What the page lacks; the role's own rules when left out. */
  missing?: Schemas.RoleRule[]
  role: Schemas.ClusterRole
  /** Nothing else is on the page. */
  page?: boolean
  framed?: boolean
}) {
  const t = useT()
  const ask = useQuery(clusterRoleQuery(role, t("cluster.roleReadsSecrets")))
  const { copied, copy } = useCopied()
  const data = shownData(ask)
  const warning = data?.readsSecrets ? t("cluster.roleReadsSecrets") : undefined
  const refusal = error === undefined ? "unreadable" : toProblem(error)
  const rules = (missing ?? data?.rules ?? []).flatMap((rule) =>
    rule.resources.map((r) => permission(rule.verbs.join("/"), r, rule.group)),
  )
  const copyRole = !data ? (
    ask.isFetching ? (
      <p role="status">{t("common.loading")}</p>
    ) : (
      <div className="flex flex-wrap items-center gap-2">
        <p className="type-meta text-secondary">{t("cluster.roleUnread")}</p>
        <Button variant="outline" size="sm" onClick={() => void ask.refetch()}>
          {t("common.retry")}
        </Button>
      </div>
    )
  ) : (
    <>
      {warning ? (
        <p className="flex items-start gap-1.5 type-meta font-medium text-warn-strong">
          <WarningIcon aria-hidden="true" className="mt-0.5 size-3.5 shrink-0" />
          {warning}
        </p>
      ) : null}
      <div>
        <Button variant="outline" size="sm" onClick={() => void copy(data.yaml)}>
          {copied ? (
            <CheckIcon aria-hidden="true" data-icon="inline-start" />
          ) : (
            <CopyIcon aria-hidden="true" data-icon="inline-start" />
          )}
          {copied ? t("common.copied") : t("cluster.copyRole")}
        </Button>
      </div>
    </>
  )
  return page ? (
    <RefusedPage refusal={refusal} what={what} missing={rules}>
      {copyRole}
    </RefusedPage>
  ) : (
    <div className={framed ? "px-5 py-3" : undefined}>
      <Refused line={framed} refusal={refusal} what={t("refused.see", what)} missing={rules}>
        {copyRole}
      </Refused>
    </div>
  )
}

/** Why a list did not load: the cluster is away, the person may not read it, or it failed. */
export function NotListed({
  error,
  what,
  resource,
  framed,
}: {
  error: Error
  what: string
  framed?: boolean
  resource: "nodes" | "pods"
}) {
  if (isUnreachable(error)) return <NotRead />
  if (!isStatus(error, 403)) return <Problem error={error} />
  return (
    <Forbidden
      framed={framed}
      error={error}
      what={what}
      missing={[{ group: "", resources: [resource], verbs: ["list"] }]}
      role="overview"
    />
  )
}
