// RBAC cannot narrow a patch to one label, so without the chart's admission policy the right also
// covers the Pod Security Admission labels: https://kubernetes.io/docs/concepts/security/pod-security-admission/#pod-security-admission-labels-for-namespaces
import { useQuery } from "@tanstack/react-query"
import WarningFillIcon from "~icons/ph/warning-fill"

import { namespaceAccessQuery } from "@/api/queries"
import { Alert, AlertDescription } from "@zeabur-oss/design-system/components/alert"
import { YamlBlock } from "@/components/yaml"
import { useT } from "@/i18n"
import { Problem } from "@/components/problem"

/** `manage`: the change also needs `zeabur-manage` (a label, where the policy guards labels).
 * `guarded`: the policy keeps a plain patch to the project's details. */
export function NamespaceAccess({
  namespace,
  adopted,
  manage,
  guarded,
}: {
  namespace: string
  adopted: boolean
  manage: boolean
  guarded: boolean
}) {
  const t = useT()
  const request = useQuery(namespaceAccessQuery(namespace, manage))
  return (
    <div className="flex min-w-0 flex-col gap-3 text-sm">
      <p>{manage ? t("access.askManage", namespace) : t("access.ask", namespace)}</p>
      {guarded && !manage ? (
        <p className="text-muted-foreground">{t("access.detailsOnly")}</p>
      ) : (
        <Alert variant="warn" role="note">
          <WarningFillIcon aria-hidden="true" />
          <AlertDescription>{t("access.alsoLabels")}</AlertDescription>
        </Alert>
      )}
      {request.error ? <Problem error={request.error} /> : null}
      {request.data ? (
        <>
          <p className="text-muted-foreground">{t("access.role")}</p>
          <YamlBlock yaml={request.data.role} label={t("access.roleLabel")} />
          <p className="text-muted-foreground">{t("access.kubectl")}</p>
          <YamlBlock
            yaml={`${adopted ? request.data.unadopt : request.data.adopt}\n`}
            label={t("access.kubectlLabel")}
          />
        </>
      ) : null}
    </div>
  )
}
