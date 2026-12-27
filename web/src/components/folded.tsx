import { Collapsible, CollapsibleTrigger } from "@zeabur-oss/design-system/components/collapsible"
import { Fragment, useState, type ReactNode } from "react"

import { useT } from "@/i18n"

/** The first `limit` rows, and one that opens the rest in place. */
export function FoldedRows<Item>({
  items,
  limit,
  keyOf,
  children,
}: {
  items: readonly Item[]
  limit: number
  keyOf: (item: Item) => string
  children: (item: Item) => ReactNode
}) {
  const t = useT()
  const [all, setAll] = useState(false)
  const more = items.length - limit
  if (items.length === 0) return null
  return (
    <Collapsible open={all} onOpenChange={setAll}>
      <div className="divide-y divide-rule">
        <ul className="divide-y divide-rule">
          {(all ? items : items.slice(0, limit)).map((item) => (
            <Fragment key={keyOf(item)}>{children(item)}</Fragment>
          ))}
        </ul>
        {more > 0 ? (
          <CollapsibleTrigger variant="row">
            {all ? t("services.showFewer") : t("common.more", more)}
          </CollapsibleTrigger>
        ) : null}
      </div>
    </Collapsible>
  )
}

const NAMES_SHOWN = 5

/** Names in one sentence. The first five show, and a button has the others; with `shown` at zero the
 * names stay behind it. */
export function FoldedNames({
  names,
  shown = NAMES_SHOWN,
}: {
  names: readonly string[]
  shown?: number
}) {
  const t = useT()
  const [all, setAll] = useState(false)
  const more = names.length - shown
  return (
    <p className="type-meta wrap-anywhere text-secondary">
      <span translate="no">
        {more > 0 && !all
          ? names.slice(0, shown).join(t("common.dot"))
          : t("common.list", [...names])}
      </span>
      {more > 0 ? (
        <>
          {" "}
          <button
            type="button"
            aria-expanded={all}
            onClick={() => setAll(!all)}
            className="font-medium text-main underline-offset-4 hover:underline"
          >
            {all ? t("services.showFewer") : shown === 0 ? t("names.show") : t("common.more", more)}
          </button>
        </>
      ) : null}
    </p>
  )
}
