import { useQuery } from "@tanstack/react-query"
import { useState } from "react"
import CheckIcon from "~icons/ph/check"
import CopyIcon from "~icons/ph/copy"
import WarningIcon from "~icons/ph/warning"

import { toProblem, type Schemas } from "@/api/client"
import { clusterRoleQuery } from "@/api/queries"
import { permission, Refused } from "@/components/refused"
import { Button } from "@zeabur-oss/design-system/components/button"
import { useT } from "@/i18n"

export function Forbidden({
  what,
  missing,
  role,
  verbs = "list",
  error,
}: {
  /** None for a part the answer marked `unreadable`. */
  error?: unknown
  what: string
  /** What the page lacks; the role's own rules when left out. */
  missing?: Schemas.RoleRule[]
  role: Schemas.ClusterRole
  /** The verbs of the role's rules. */
  verbs?: string
}) {
  const t = useT()
  const ask = useQuery(clusterRoleQuery(role, t("cluster.roleReadsSecrets")))
  const [copied, setCopied] = useState(false)
  const warning = ask.data?.readsSecrets ? t("cluster.roleReadsSecrets") : undefined
  const copy = async () => {
    if (!ask.data) return
    try {
      await navigator.clipboard.writeText(ask.data.yaml)
      setCopied(true)
      window.setTimeout(() => setCopied(false), 1500)
    } catch {
      setCopied(false)
    }
  }
  return (
    <Refused
      refusal={error === undefined ? "unreadable" : toProblem(error)}
      what={t("refused.see", what)}
      missing={(missing ?? ask.data?.rules ?? []).flatMap((rule) =>
        rule.resources.map((r) => permission(verbs, r, rule.group)),
      )}
    >
      {warning ? (
        <p className="flex items-start gap-1.5 type-meta font-medium text-warn-strong">
          <WarningIcon aria-hidden="true" className="mt-0.5 size-3.5 shrink-0" />
          {warning}
        </p>
      ) : null}
      <div>
        <Button variant="outline" size="sm" disabled={!ask.data} onClick={() => void copy()}>
          {copied ? (
            <CheckIcon aria-hidden="true" data-icon="inline-start" />
          ) : (
            <CopyIcon aria-hidden="true" data-icon="inline-start" />
          )}
          {copied ? t("common.copied") : t("cluster.copyRole")}
        </Button>
      </div>
    </Refused>
  )
}
