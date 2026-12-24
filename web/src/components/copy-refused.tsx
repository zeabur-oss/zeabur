import { useRef } from "react"

import { useT } from "@/i18n"
import { refusedCopy } from "@/lib/copy"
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
import { Textarea } from "@zeabur-oss/design-system/components/textarea"

/** The text of a copy the browser refused, over any page and any dialog. */
export function CopyRefused() {
  const t = useT()
  const refused = refusedCopy.useValue()
  const field = useRef<HTMLTextAreaElement>(null)
  if (!refused) return null
  return (
    <Dialog open onOpenChange={(open) => (open ? undefined : refusedCopy.set(null))}>
      <DialogContent variant="compact" initialFocus={field}>
        <DialogHeader closeLabel={t("common.close")}>
          <DialogTitle>{t("copy.refused")}</DialogTitle>
          <DialogDescription>{t("copy.selected")}</DialogDescription>
        </DialogHeader>
        <DialogBody>
          <Textarea
            ref={field}
            readOnly
            mono
            className="max-h-60"
            value={refused.text}
            aria-label={t("copy.text")}
            onFocus={(event) => event.currentTarget.select()}
            onCopy={refused.onCopied}
          />
        </DialogBody>
        <DialogFooter>
          <DialogClose render={<Button size="sm" />}>{t("common.close")}</DialogClose>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  )
}
