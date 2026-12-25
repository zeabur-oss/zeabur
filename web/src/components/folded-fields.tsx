import { useState, type ReactNode } from "react"
import CaretRightIcon from "~icons/ph/caret-right"

import { useT } from "@/i18n"
import { cn } from "@/lib/utils"
import {
  Collapsible,
  CollapsibleContent,
  CollapsibleTrigger,
} from "@zeabur-oss/design-system/components/collapsible"

/** "More settings", or `label`, open while one of its fields is `refused`. */
export function FoldedFields({
  label,
  refused,
  className = "gap-5 pt-4",
  children,
}: {
  label?: string
  refused: boolean
  /** The space above the fields and between them. */
  className?: string
  children: ReactNode
}) {
  const t = useT()
  const [open, setOpen] = useState(false)
  return (
    <Collapsible open={open || refused} onOpenChange={setOpen}>
      <CollapsibleTrigger variant="disclosure">
        <CaretRightIcon aria-hidden="true" />
        {label ?? t("add.more")}
      </CollapsibleTrigger>
      <CollapsibleContent>
        <div className={cn("flex flex-col", className)}>{children}</div>
      </CollapsibleContent>
    </Collapsible>
  )
}
