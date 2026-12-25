import { useT } from "@/i18n"
import type { Ref } from "@/lib/objects"
import { reasonsOf, type Placement } from "@/model/object-map"
import { reasonWords } from "@/routes/objects/words"
import { Button } from "@zeabur-oss/design-system/components/button"
import {
  Popover,
  PopoverContent,
  PopoverTrigger,
} from "@zeabur-oss/design-system/components/popover"

/** The fields that tie the object to the others: the first one, and all of them after a click. */
export function Relation({ placement, of, root }: { placement: Placement; of: Ref; root?: Ref }) {
  const t = useT()
  const reasons = reasonsOf(placement, of, root).map((reason) => reasonWords(t, reason))
  const words = [...new Set(reasons)]
  const [first] = words
  if (!first) return null
  return (
    <Popover>
      <PopoverTrigger render={<Button variant="ghost" size="xs" className="ml-auto min-w-0" />}>
        <span className="truncate">
          {words.length === 1 ? first : t("objects.relations", words.length)}
        </span>
      </PopoverTrigger>
      <PopoverContent align="end" className="w-80">
        <ul className="flex flex-col gap-2 px-2 py-1.5 text-xs wrap-anywhere">
          {words.map((line) => (
            <li key={line}>{line}</li>
          ))}
        </ul>
      </PopoverContent>
    </Popover>
  )
}
