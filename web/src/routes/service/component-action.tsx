import { OpenComponentButton, useOpenComponent } from "@/components/component-installs"
import { usePages } from "@/components/gate"
import { useT } from "@/i18n"
import type { ReactNode } from "react"
import { Button } from "@zeabur-oss/design-system/components/button"

/** A button that opens a component, and what `beside` has. Who may not see the cluster's components
 * reads whom to ask instead. */
export function ComponentAction({
  id,
  link = false,
  beside,
  children,
}: {
  id: string
  /** A link in a sentence instead of a button. */
  link?: boolean
  beside?: ReactNode
  children: string
}) {
  const t = useT()
  const open = useOpenComponent()
  const { open: may, pending } = usePages(["components"])
  if (pending) return null
  if (!may)
    return link ? t("refused.ask") : <p className="type-body text-secondary">{t("refused.ask")}</p>
  if (link)
    return (
      <OpenComponentButton id={id} className="underline underline-offset-2">
        {children}
      </OpenComponentButton>
    )
  return (
    <div className="flex flex-wrap items-center gap-2">
      <Button variant="outline" size="sm" onClick={() => open(id)}>
        {children}
      </Button>
      {beside}
    </div>
  )
}
