import { useState } from "react"

import { namespaceQuery, queryClient } from "@/api/queries"
import { NamespaceAccess } from "@/components/namespace-access"
import { usePlanner } from "@/components/plan/planner"
import { Button } from "@zeabur-oss/design-system/components/button"
import {
  Dialog,
  DialogHeader,
  DialogBody,
  DialogContent,
  DialogTitle,
} from "@zeabur-oss/design-system/components/dialog"
import { useT } from "@/i18n"
import { mayAdopt } from "@/model/project"

/** Whether the person may adopt it or let it go, and whether the policy guards its labels. */
async function adoptHint(namespace: string): Promise<{ allowed: boolean; guarded: boolean }> {
  try {
    const ns = await queryClient.query({ ...namespaceQuery(namespace), staleTime: 0 })
    return { allowed: mayAdopt(ns), guarded: ns.labelsGuarded }
  } catch {
    // The hint could not be read; the plan and its dry run will say.
    return { allowed: true, guarded: false }
  }
}

/** Adopting or letting go: the plan, or what rights it needs when the person lacks them. */
function useAdopt(namespace: string, adopted: boolean) {
  const t = useT()
  const planner = usePlanner(namespace)
  const [help, setHelp] = useState<{ guarded: boolean }>()
  const [checking, setChecking] = useState(false)
  const start = async () => {
    setChecking(true)
    const { allowed, guarded } = await adoptHint(namespace)
    setChecking(false)
    if (!allowed) {
      setHelp({ guarded })
      return
    }
    planner.plan(
      adopted
        ? {
            title: t("title.unadopt", namespace),
            changes: [{ op: "unadopt" }],
            summary: {
              lines: [t("unadopt.runs")],
              action: t("projectSettings.removeAction"),
              rows: [{ title: t("unadopt.others"), hint: t("unadopt.back") }],
            },
          }
        : { title: t("title.adopt", namespace), changes: [{ op: "adopt" }] },
    )
  }
  const dialogs = (
    <>
      {planner.dialog}
      {help ? (
        <AccessDialog
          namespace={namespace}
          manage={help.guarded}
          guarded={help.guarded}
          onClose={() => setHelp(undefined)}
        />
      ) : null}
    </>
  )
  return { start: () => void start(), checking, dialogs }
}

export function AdoptButton({
  namespace,
  adopted,
  variant = "secondary",
  label,
}: {
  namespace: string
  adopted: boolean
  variant?: "default" | "secondary" | "destructive"
  label?: string
}) {
  const t = useT()
  const adopt = useAdopt(namespace, adopted)
  return (
    <>
      <Button variant={variant} disabled={adopt.checking} onClick={adopt.start}>
        {label ?? (adopted ? t("action.unadopt") : t("action.adopt"))}
      </Button>
      {adopt.dialogs}
    </>
  )
}

export function AccessDialog({
  namespace,
  manage,
  guarded,
  onClose,
}: {
  namespace: string
  manage: boolean
  guarded: boolean
  onClose: () => void
}) {
  const t = useT()
  return (
    <Dialog open onOpenChange={(open) => (open ? undefined : onClose())}>
      <DialogContent>
        <DialogHeader closeLabel={t("common.close")}>
          <DialogTitle>{t("access.title", namespace)}</DialogTitle>
        </DialogHeader>
        <DialogBody>
          <NamespaceAccess namespace={namespace} manage={manage} guarded={guarded} />
        </DialogBody>
      </DialogContent>
    </Dialog>
  )
}
