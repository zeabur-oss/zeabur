import type { ReactNode } from "react"

import type { PlanStepState } from "@/components/plan/planner"
import { GateTip, type Gate } from "@/components/gate"
import { useT } from "@/i18n"
import { YamlButton } from "@/components/plan/yaml-button"
import { Button } from "@zeabur-oss/design-system/components/button"
import { Drawer } from "@zeabur-oss/design-system/components/drawer"

/** A form in a drawer whose plan is the drawer's second step, with Back to the form. */
export function PlanDrawer({
  step,
  title,
  description,
  footer,
  onClose,
  children,
}: {
  step: PlanStepState
  title: ReactNode
  description?: ReactNode
  footer: ReactNode
  onClose: () => void
  children: ReactNode
}) {
  const asked = step.asked
  return (
    <FormDrawer
      onClose={onClose}
      title={asked ? asked.title : title}
      description={asked ? undefined : description}
      footer={asked ? <div ref={step.footerRef} className="w-full" /> : footer}
    >
      <div hidden={!!asked}>{children}</div>
      {step.view}
    </FormDrawer>
  )
}

/** A form in a drawer. */
export function FormDrawer({
  title,
  description,
  footer,
  onClose,
  children,
}: {
  title: ReactNode
  description?: ReactNode
  footer: ReactNode
  onClose: () => void
  children: ReactNode
}) {
  const t = useT()
  return (
    <Drawer
      open
      onOpenChange={(next) => {
        if (!next) onClose()
      }}
      title={title}
      description={description}
      closeLabel={t("common.close")}
      footer={footer}
    >
      {children}
    </Drawer>
  )
}

/** A plan drawer's form: Enter reviews the changes, as the footer's button does. */
export function ReviewForm({ onReview, children }: { onReview: () => void; children: ReactNode }) {
  return (
    <form
      noValidate
      className="flex flex-col gap-4"
      onSubmit={(event) => {
        event.preventDefault()
        // A drawer opened from another form is still inside it for React.
        event.stopPropagation()
        onReview()
      }}
    >
      {children}
    </form>
  )
}

/** A form's footer: its YAML at the left, then cancel and the button that does it. */
export function ReviewFooter({
  onCancel,
  onReview,
  yaml = false,
  disabled,
  note,
  label,
  gate,
}: {
  onCancel: () => void
  /** With `yaml`, to see the YAML before anything is applied. */
  onReview: (yaml?: boolean) => void
  /** The form can show the YAML of its change. */
  yaml?: boolean
  disabled?: boolean
  note?: ReactNode
  /** The review button's words, when not "Review changes". */
  label?: ReactNode
  /** Why the person may not send the changes, when they may not. */
  gate?: Gate
}) {
  const t = useT()
  const review = (
    <Button size="sm" disabled={disabled} onClick={() => onReview()}>
      {label ?? t("edit.review")}
    </Button>
  )
  return (
    <div className="flex items-center justify-end gap-2">
      {yaml ? (
        <YamlButton disabled={disabled || gate?.open === false} onClick={() => onReview(true)} />
      ) : null}
      {note ? <span className="mr-auto type-meta text-muted-foreground">{note}</span> : null}
      <Button variant="ghost" size="sm" onClick={onCancel}>
        {t("edit.cancel")}
      </Button>
      {gate ? <GateTip gate={gate}>{review}</GateTip> : review}
    </div>
  )
}
