import { useT } from "@/i18n"
import type { Ref } from "@/lib/objects"
import { reasonsOf, type Placement } from "@/model/object-map"
import { reasonWords } from "@/routes/objects/words"
import { Tooltip } from "@zeabur-oss/design-system/components/tooltip"

/** The fields that tie the object to the others: the first one, and all of them on a tooltip. */
export function Relation({ placement, of, root }: { placement: Placement; of: Ref; root?: Ref }) {
  const t = useT()
  const reasons = reasonsOf(placement, of, root).map((reason) => reasonWords(t, reason))
  const words = [...new Set(reasons)]
  const [first] = words
  if (!first) return null
  return (
    <Tooltip
      content={
        <ul className="flex flex-col gap-1 wrap-anywhere">
          {words.map((line) => (
            <li key={line}>{line}</li>
          ))}
        </ul>
      }
    >
      <button
        type="button"
        className="ml-auto min-w-0 truncate rounded text-xs text-secondary hover:text-main"
      >
        {words.length === 1 ? first : t("objects.relations", words.length)}
      </button>
    </Tooltip>
  )
}
