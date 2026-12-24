import { Button } from "@zeabur-oss/design-system/components/button"
import {
  Dialog,
  DialogContent,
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
      <DialogContent variant="compact">
        <div className="flex flex-col gap-2 px-5 pt-4 pb-3">
          <DialogTitle className="wrap-anywhere">{title ?? t("draft.leaveTitle")}</DialogTitle>
          <DialogDescription>{children}</DialogDescription>
        </div>
        <div className="flex justify-end gap-2 border-t px-5 py-3">
          <Button variant="ghost" size="sm" onClick={onStay}>
            {t("draft.stay")}
          </Button>
          <Button variant="destructive" size="sm" onClick={onLeave}>
            {t("draft.leave")}
          </Button>
        </div>
      </DialogContent>
    </Dialog>
  )
}
