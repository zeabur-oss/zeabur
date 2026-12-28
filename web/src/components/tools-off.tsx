import TerminalWindowIcon from "~icons/ph/terminal-window"

import { EmptyPage } from "@/components/empty-page"
import { useT } from "@/i18n"
import type { toolsLauncher } from "@/model/terminal"

/** Why no kubectl terminal opens here. */
export function ToolsOff({
  notice,
}: {
  notice: NonNullable<ReturnType<typeof toolsLauncher>["notice"]>
}) {
  const t = useT()
  return (
    <EmptyPage
      icon={TerminalWindowIcon}
      title={t(notice.title)}
      text={"text" in notice ? t(notice.text) : undefined}
      framed
    />
  )
}
