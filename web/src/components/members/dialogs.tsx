import { useMutation } from "@tanstack/react-query"
import { toast } from "sonner"

import type { Schemas } from "@/api/client"
import { refreshMembers } from "@/api/members"
import { Consequence, Frame } from "@/components/members/frame"
import { Problem } from "@/components/problem"
import { useT } from "@/i18n"
import { linkState, type SetupLinks } from "@/model/members"
import { Button } from "@zeabur-oss/design-system/components/button"

/** A confirmation: the consequence first when there is one, the button naming the action. */
export function ConfirmDialog({
  title,
  consequence,
  lines = [],
  action,
  done,
  run,
  onClose,
}: {
  title: string
  consequence?: string
  lines?: string[]
  action: string
  /** What to say once it is done, when nothing else shows it. */
  done?: string
  run: () => Promise<void>
  onClose: () => void
}) {
  const t = useT()
  const mutation = useMutation({
    mutationFn: run,
    onSuccess: () => {
      if (done) toast.success(done)
      refreshMembers()
      onClose()
    },
  })
  return (
    <Frame
      title={title}
      wide={consequence !== undefined}
      onClose={onClose}
      footer={
        <>
          <Button variant="ghost" size="sm" onClick={onClose}>
            {t("plan.cancel")}
          </Button>
          <Button
            size="sm"
            variant={consequence !== undefined ? "destructive" : "default"}
            loading={mutation.isPending}
            onClick={() => mutation.mutate()}
          >
            {action}
          </Button>
        </>
      }
    >
      {consequence ? <Consequence>{consequence}</Consequence> : null}
      {lines.map((line) => (
        <p key={line} className={consequence ? "text-muted-foreground" : undefined}>
          {line}
        </p>
      ))}
      {mutation.isError ? <Problem error={mutation.error} /> : null}
    </Frame>
  )
}

/** Why no link can be made, or why one made would not work yet. */
export function LinksUnavailable({ links }: { links: SetupLinks }) {
  const t = useT()
  const state = linkState(links)
  if (state === "ready") return null
  return (
    <p className="type-body text-secondary">
      {state === "no-issuer" ? t("members.noIssuer") : t("members.notRedeemed")}
    </p>
  )
}

/** Why a change is not offered: the cluster does not allow it. */
export function ManageDenied({ hint, denied }: { hint: Schemas.AccessReview; denied: string }) {
  if (!hint.denied) return null
  return <p className="type-body text-secondary">{denied}</p>
}
