import TerminalIcon from "~icons/ph/terminal"

import { useOpening, useOpenTerminal, useClusterTools } from "@/components/open-terminal"
import { useT } from "@/i18n"
import { Button } from "@zeabur-oss/design-system/components/button"
import { Tooltip } from "@zeabur-oss/design-system/components/tooltip"

/** Opens a root shell on a server, for a cluster administrator; `compact` shows its icon alone. */
export function ServerTerminal({
  server,
  compact = false,
  variant,
}: {
  server: string
  compact?: boolean
  variant: "ghost" | "outline"
}) {
  const t = useT()
  const open = useOpenTerminal()
  const opening = useOpening("server", server)
  const { serverReady } = useClusterTools()
  if (!serverReady) return null
  return (
    <Tooltip content={t("nodeShell.action")}>
      <Button
        variant={variant}
        size={compact ? "icon-sm" : "sm"}
        aria-label={t("nodeShell.actionOn", server)}
        loading={opening}
        onClick={() => open.server(server)}
      >
        {opening ? null : (
          <TerminalIcon aria-hidden="true" data-icon={compact ? undefined : "inline-start"} />
        )}
        {compact ? null : t("nodeShell.terminal")}
      </Button>
    </Tooltip>
  )
}
