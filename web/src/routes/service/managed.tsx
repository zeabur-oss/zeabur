import type { ReactElement } from "react"

import { GateTip, type Gate } from "@/components/gate"
import { useT } from "@/i18n"
import { Tooltip } from "@zeabur-oss/design-system/components/tooltip"

/** A control that changes the service: with `tool` managing it, a tooltip names the tool. */
export function Managed({
  tool,
  gate,
  children,
}: {
  tool?: string
  gate: Gate
  children: ReactElement
}) {
  const t = useT()
  if (!tool) return <GateTip gate={gate}>{children}</GateTip>
  return (
    <Tooltip content={t("ops.managedEdit", tool)}>
      <span>{children}</span>
    </Tooltip>
  )
}
