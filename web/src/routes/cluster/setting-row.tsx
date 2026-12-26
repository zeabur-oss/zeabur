// One setting of the cluster: a row that says what is true now, and the drawer that changes it.
import { CardRow } from "@zeabur-oss/design-system/components/card"
import type { UseMutationResult } from "@tanstack/react-query"
import { useState, type ReactNode } from "react"

import { isStatus, unreadWhy, type Schemas } from "@/api/client"
import { useAnchor } from "@/components/part-nav"
import { FormDrawer, ReviewFooter, ReviewForm } from "@/components/plan/plan-drawer"
import { Problem } from "@/components/problem"
import { StatusDot } from "@/components/status"
import { useT } from "@/i18n"
import { isRefused, resourceOf } from "@/lib/status"
import { Button } from "@zeabur-oss/design-system/components/button"

type Health = Schemas.Health

/** What a link such as `/cluster/settings#cluster-domains` scrolls to. */
export function Anchor({ id, children }: { id: string; children: ReactNode }) {
  const ref = useAnchor<HTMLDivElement>(id)
  return (
    <div ref={ref} id={id} className="scroll-mt-6">
      {children}
    </div>
  )
}

interface Read {
  error: Error | null
  data?: { errors: Schemas.Status[] }
}

/** Why a setting's value is not known; the server answers with its default then. */
export function useUnread() {
  const t = useT()
  return (query: Read): string | undefined => {
    const error = unreadWhy(query)
    const kept = query.data?.errors.find((e) => resourceOf(e) === "configmaps")
    if (isStatus(error, 403) || isRefused(kept)) return t("clusterSettings.unreadRights")
    return error || kept ? t("clusterSettings.unread") : undefined
  }
}

/** Whether Zeabur keeps the setting in the cluster, and the person may change it there. */
export const mayChange = (setting: {
  storedIn?: Schemas.ObjectReference | null
  canChange: Schemas.AccessReview
}) => Boolean(setting.storedIn) && !setting.canChange.denied

export function SettingLine({
  id,
  title,
  now,
  health,
  button,
  startOpen = false,
  drawer,
  children,
}: {
  id?: string
  title: ReactNode
  /** What is true now. */
  now: ReactNode
  /** Only when something is wrong. */
  health?: Health
  /** The button's words, when not "Edit". */
  button?: string
  startOpen?: boolean
  /** The form behind the button; without one the row only says what is set. */
  drawer?: (close: () => void) => ReactNode
  /** Another control in place of the button. */
  children?: ReactNode
}) {
  const t = useT()
  const [open, setOpen] = useState(startOpen)
  const row = (
    <CardRow
      label={
        <span className="flex items-center gap-2">
          {health ? <StatusDot health={health} /> : undefined}
          {title}
        </span>
      }
      description={<span className="wrap-anywhere">{now}</span>}
    >
      {children}
      {drawer ? (
        <Button
          variant="secondary"
          aria-label={
            button || typeof title !== "string" ? undefined : t("projectSettings.editOf", title)
          }
          onClick={() => setOpen(true)}
        >
          {button ?? t("projectSettings.edit")}
        </Button>
      ) : null}
      {open ? drawer?.(() => setOpen(false)) : null}
    </CardRow>
  )
  return id ? <Anchor id={id}>{row}</Anchor> : row
}

/** The form of one setting, saved in one step. `value` is undefined while it cannot be saved. */
export function SaveDrawer<T>({
  title,
  value,
  save,
  note,
  reset,
  onClose,
  children,
}: {
  title: string
  value: T | undefined
  save: UseMutationResult<unknown, Error, T>
  /** What saving does, in the footer. */
  note?: string
  /** Goes back to a value the form does not offer. */
  reset?: { label: string; value: T }
  onClose: () => void
  children: ReactNode
}) {
  const t = useT()
  const send = (next: T | undefined) => {
    if (next === undefined || save.isPending) return
    save.mutate(next, { onSuccess: onClose })
  }
  return (
    <FormDrawer
      title={title}
      onClose={onClose}
      footer={
        <ReviewFooter
          onCancel={onClose}
          onReview={() => send(value)}
          disabled={value === undefined || save.isPending}
          note={note}
          label={t("projectSettings.save")}
        />
      }
    >
      <ReviewForm onReview={() => send(value)}>
        {children}
        {reset ? (
          <div>
            <Button
              type="button"
              variant="secondary"
              disabled={save.isPending}
              onClick={() => send(reset.value)}
            >
              {reset.label}
            </Button>
          </div>
        ) : null}
        {save.isError ? <Problem error={save.error} what={title} /> : null}
      </ReviewForm>
    </FormDrawer>
  )
}
