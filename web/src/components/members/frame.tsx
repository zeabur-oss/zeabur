import { useState, type ReactNode } from "react"
import WarningFillIcon from "~icons/ph/warning-fill"
import XIcon from "~icons/ph/x"

import { useT } from "@/i18n"
import { Alert, AlertDescription } from "@zeabur-oss/design-system/components/alert"
import { Button } from "@zeabur-oss/design-system/components/button"
import {
  Dialog,
  DialogClose,
  DialogContent,
  DialogTitle,
} from "@zeabur-oss/design-system/components/dialog"
import { Drawer } from "@zeabur-oss/design-system/components/drawer"

/** The frame every dialog here shares with the plan's: title, body, then the buttons. */
export function Frame({
  title,
  wide,
  onClose,
  children,
  footer,
}: {
  title: string
  wide?: boolean
  onClose: () => void
  children: ReactNode
  footer: ReactNode
}) {
  const t = useT()
  return (
    <Dialog open onOpenChange={(open) => (open ? undefined : onClose())}>
      <DialogContent variant={wide ? "wide" : "compact"}>
        <div className="flex items-center gap-2 border-b px-5 py-3">
          <div className="min-w-0 flex-1 truncate">
            <DialogTitle>{title}</DialogTitle>
          </div>
          <DialogClose
            render={<Button variant="ghost" size="icon-sm" aria-label={t("common.close")} />}
          >
            <XIcon aria-hidden="true" />
          </DialogClose>
        </div>
        <div className="flex min-h-0 flex-1 flex-col gap-3 overflow-y-auto px-5 py-4 text-sm">
          {children}
        </div>
        <div className="flex flex-wrap items-center justify-end gap-2 border-t px-5 py-3">
          {footer}
        </div>
      </DialogContent>
    </Dialog>
  )
}

/** A step that takes the place of a drawer's form: its plan, or the link it made. */
export interface Step {
  title?: string
  body: ReactNode
  footer: ReactNode
  /** Closing the drawer while this step shows, when that is not closing it at once. */
  onClose?: () => void
}

/** A form in a drawer that stays one drawer through its steps. The form keeps its state below. */
export function StepDrawer({
  title,
  description,
  footer,
  step,
  onClose,
  children,
}: {
  title: string
  description?: ReactNode
  footer?: ReactNode
  /** The step to show in place of the form. */
  step: Step | undefined
  onClose: () => void
  children?: ReactNode
}) {
  const t = useT()
  const close = step?.onClose ?? onClose
  return (
    <Drawer
      open
      size="md"
      title={step?.title ?? title}
      description={step?.title ? undefined : description}
      closeLabel={t("common.close")}
      // A press outside must not close a step that asks first.
      dismissible={!step?.onClose}
      onOpenChange={(open) => (open ? undefined : close())}
      footer={step ? step.footer : footer}
    >
      {step?.body}
      <div hidden={step !== undefined}>{children}</div>
    </Drawer>
  )
}

/** The end of a step that shows something this one time. Closing before it was copied asks first,
 * and only the button closes it then. */
export function useCopyFirst(notCopied: string, onDone: () => void) {
  const t = useT()
  const [copied, setCopied] = useState(false)
  const [asking, setAsking] = useState(false)
  const done = () => {
    setCopied(false)
    setAsking(false)
    onDone()
  }
  const unsaved = asking && !copied
  const onClose = () => (copied ? done() : setAsking(true))
  return {
    onCopied: () => setCopied(true),
    onClose,
    footer: (
      <div className="flex w-full flex-wrap items-center justify-end gap-2">
        {unsaved ? (
          <p role="alert" className="mr-auto type-meta text-warn-strong">
            {notCopied}
          </p>
        ) : null}
        <Button
          size="sm"
          variant={copied ? "default" : "outline"}
          onClick={unsaved ? done : onClose}
        >
          {t(unsaved ? "link.closeAnyway" : "link.done")}
        </Button>
      </div>
    ),
  }
}

/** What will be lost, first, in the plan's warning callout. */
export function Consequence({ children }: { children: ReactNode }) {
  return (
    <Alert variant="warn" role="note">
      <WarningFillIcon aria-hidden="true" />
      <AlertDescription>{children}</AlertDescription>
    </Alert>
  )
}
