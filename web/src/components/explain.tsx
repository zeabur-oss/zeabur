import type { ReactNode } from "react"
import {
  Popover,
  PopoverContent,
  PopoverTrigger,
} from "@zeabur-oss/design-system/components/popover"
/** A word a first-time user may not know: pressing it says what it means in one sentence. */
export function Explain({ means, children }: { means: string; children: ReactNode }) {
  return (
    <Popover>
      <PopoverTrigger>
        <span className="cursor-help underline decoration-dotted underline-offset-4">
          {children}
        </span>
      </PopoverTrigger>
      <PopoverContent>
        <p className="px-2 py-1.5 type-body text-pretty text-main">{means}</p>
      </PopoverContent>
    </Popover>
  )
}
