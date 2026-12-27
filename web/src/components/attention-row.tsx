import { ListRow } from "@zeabur-oss/design-system/components/list-row"
import type { ReactNode } from "react"

import { StatusDot } from "@/components/status"
import { useT } from "@/i18n"
import type { Health } from "@/model/service"

/** One thing to look at: its state, what it is, and one step. */
export function AttentionRow({
  health,
  title,
  detail,
  children,
}: {
  health?: Health
  title: ReactNode
  detail?: ReactNode
  children: ReactNode
}) {
  const t = useT()
  return (
    <ListRow
      leading={
        health ? (
          <>
            <StatusDot health={health} className="shrink-0" />
            <span className="sr-only">
              {t(health === "fail" ? "status.failed" : "status.degraded")}
            </span>
          </>
        ) : null
      }
      title={title}
      description={detail}
      actions={children}
    />
  )
}
