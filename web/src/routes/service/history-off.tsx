import type { ReactNode } from "react"

import { useT } from "@/i18n"

/** Keep the data Kubernetes still has. */
export function HistoryOff({ children }: { children?: ReactNode }) {
  const t = useT()
  return (
    <>
      <p className="text-sm text-secondary">{t("history.disabled")}</p>
      {children}
    </>
  )
}
