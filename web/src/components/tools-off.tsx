import { useT } from "@/i18n"
import type { toolsLauncher } from "@/model/terminal"
import { cn } from "@/lib/utils"

/** Why no kubectl terminal opens here. */
export function ToolsOff({
  notice,
  className,
}: {
  notice: ReturnType<typeof toolsLauncher>["notice"]
  className?: string
}) {
  const t = useT()
  return notice ? <p className={cn("text-sm text-secondary", className)}>{t(notice)}</p> : null
}
