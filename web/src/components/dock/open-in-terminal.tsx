import TerminalWindowIcon from "~icons/ph/terminal-window"

import { useT } from "@/i18n"
import { openClusterKubectl } from "@/lib/dock"
import { Button } from "@zeabur-oss/design-system/components/button"

export function OpenClusterKubectl({ ready }: { ready: boolean }) {
  const t = useT()
  if (!ready) return null
  return (
    <Button variant="outline" size="sm" onClick={() => openClusterKubectl()}>
      <TerminalWindowIcon aria-hidden="true" data-icon="inline-start" />
      {t("action.openToolsTerminal")}
    </Button>
  )
}
