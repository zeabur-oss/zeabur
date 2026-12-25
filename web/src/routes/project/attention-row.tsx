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
    <li className="flex items-center gap-x-4 px-4 py-3">
      {health ? (
        <>
          <StatusDot health={health} className="shrink-0" />
          <span className="sr-only">
            {t(health === "fail" ? "status.failed" : "status.degraded")}
          </span>
        </>
      ) : null}
      <div className="flex min-w-0 flex-1 flex-col gap-0.5">
        <span className="font-medium wrap-anywhere text-main">{title}</span>
        {detail ? (
          <span className="type-meta wrap-anywhere text-muted-foreground">{detail}</span>
        ) : null}
      </div>
      <div className="shrink-0">{children}</div>
    </li>
  )
}
