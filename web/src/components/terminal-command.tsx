import { CommandText } from "@/components/bits"
import { useT } from "@/i18n"
import { useCopied } from "@/lib/copy"
import { terminalCommand } from "@/lib/terminal-command"
import { Button } from "@zeabur-oss/design-system/components/button"
import {
  Dialog,
  DialogBody,
  DialogClose,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "@zeabur-oss/design-system/components/dialog"

/** The command for a terminal that Zeabur did not open, over any page. */
export function TerminalCommandDialog() {
  const t = useT()
  const asked = terminalCommand.useValue()
  const { copied, copy } = useCopied()
  if (!asked) return null
  return (
    <Dialog open onOpenChange={(open) => (open ? undefined : terminalCommand.set(null))}>
      <DialogContent variant="compact">
        <DialogHeader closeLabel={t("common.close")}>
          <DialogTitle>{t("ownTerminal.title", asked.place)}</DialogTitle>
          <DialogDescription>{t(`ownTerminal.why.${asked.why}`)}</DialogDescription>
        </DialogHeader>
        <DialogBody>
          <div className="grid gap-3">
            {asked.said ? (
              <p className="text-sm break-words text-secondary" translate="no">
                {asked.said}
              </p>
            ) : null}
            <div className="rounded-lg border bg-muted/30">
              <CommandText text={asked.command} />
            </div>
            {asked.server ? (
              <p className="text-sm text-secondary">{t("ownTerminal.leftPod", asked.place)}</p>
            ) : null}
          </div>
        </DialogBody>
        <DialogFooter>
          <DialogClose render={<Button variant="outline" size="sm" />}>
            {t("common.close")}
          </DialogClose>
          <Button size="sm" onClick={() => void copy(asked.command)}>
            {copied ? t("common.copied") : t("ownTerminal.copy")}
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  )
}
