import { Button } from "@zeabur-oss/design-system/components/button"
import {
  Dialog,
  DialogContent,
  DialogHeader,
  DialogFooter,
  DialogBody,
  DialogDescription,
  DialogTitle,
} from "@zeabur-oss/design-system/components/dialog"
import { useT } from "@/i18n"

/** Asks before a page with changes that were not saved is left. */
export function LeaveDialog({
  title,
  children,
  onStay,
  onLeave,
}: {
  title?: string
  /** What is lost. */
  children: string
  onStay: () => void
  onLeave: () => void
}) {
  const t = useT()
  return (
    <Dialog open onOpenChange={(open) => (open ? undefined : onStay())}>
      <DialogContent>
        <DialogHeader close={false}>
          <DialogTitle>{title ?? t("draft.leaveTitle")}</DialogTitle>
        </DialogHeader>
        <DialogBody>
          <DialogDescription>{children}</DialogDescription>
        </DialogBody>
        <DialogFooter>
          <Button variant="ghost" onClick={onStay}>
            {t("draft.stay")}
          </Button>
          <Button variant="destructive" onClick={onLeave}>
            {t("draft.leave")}
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  )
}
