import type { ReactNode } from "react"
import { StatusDot } from "@/components/status"
import type { Health } from "@/model/service"
/** The page's answer under its title: one sentence with its state, then facts beside it. */
export function PageState({
  health,
  sentence,
  children,
}: {
  health?: Health
  sentence?: ReactNode
  children?: ReactNode
}) {
  return (
    <div className="flex min-h-5 min-w-0 flex-wrap items-center gap-x-4 gap-y-1 type-body text-secondary">
      {sentence ? (
        <p className="flex min-w-0 items-center gap-2 font-medium text-main">
          {health ? <StatusDot health={health} /> : null}
          <span className="min-w-0">{sentence}</span>
        </p>
      ) : null}
      {children}
    </div>
  )
}
