// What every page is built from: a title on the page and one white sheet of rows under it.
import { useState, type ReactNode } from "react"
import CaretDownIcon from "~icons/ph/caret-down"

import { StatusDot } from "@/components/status"
import { useT } from "@/i18n"
import { cn } from "@/lib/utils"
import type { Health } from "@/model/service"
import {
  Popover,
  PopoverContent,
  PopoverTrigger,
} from "@zeabur-oss/design-system/components/popover"
import { SectionHeader } from "@zeabur-oss/design-system/components/section-header"

export function Section({
  id,
  title,
  count,
  description,
  action,
  children,
}: {
  id: string
  title: ReactNode
  count?: ReactNode
  description?: ReactNode
  action?: ReactNode
  children: ReactNode
}) {
  return (
    <section aria-labelledby={id} className="flex min-w-0 flex-col gap-3">
      <SectionHeader
        id={id}
        title={title}
        count={count}
        description={description}
        action={action}
      />
      <Sheet>{children}</Sheet>
    </section>
  )
}

/** The rows of a section, a hairline between them. A sheet never holds another box. */
export function Sheet({ children }: { children: ReactNode }) {
  return (
    <div className="min-w-0 divide-y divide-v2-border overflow-hidden rounded-xl border border-v2-border bg-card">
      {children}
    </div>
  )
}

/** Facts in a sheet, every value at one left edge. */
export function Facts({ children }: { children: ReactNode }) {
  return <dl className="divide-y divide-v2-border empty:hidden">{children}</dl>
}

export function Fact({
  label,
  action,
  tall = false,
  children,
}: {
  label: ReactNode
  action?: ReactNode
  /** The value has several lines; the label lines up with the first. */
  tall?: boolean
  children: ReactNode
}) {
  return (
    <div
      className={cn(
        "flex min-h-12 min-w-0 gap-x-4 gap-y-0.5 px-5 type-body max-sm:flex-wrap",
        tall ? "items-start py-3.5" : "items-center py-2.5",
      )}
    >
      <dt className="w-fact-label shrink-0 text-secondary max-sm:w-full">{label}</dt>
      <dd className="flex min-w-0 flex-1 items-center gap-2 text-main">{children}</dd>
      {action ? <dd className="flex shrink-0 items-center">{action}</dd> : null}
    </div>
  )
}

/** Something that needs a person, or is under way: its state, what it is, and what to do. */
export function Entry({
  health,
  title,
  action,
  children,
}: {
  health: Health
  title: ReactNode
  /** The next step, at the right edge; under the text in a narrow entry. */
  action?: ReactNode
  children?: ReactNode
}) {
  return (
    <div className="@container">
      <div className="flex min-w-0 flex-col gap-x-6 gap-y-3 px-5 py-4 @2xl:flex-row @2xl:items-center">
        <div className="relative flex min-w-0 flex-1 flex-col gap-1.5 pl-4.75 type-body">
          <span className="absolute left-0 flex h-5 items-center">
            <StatusDot health={health} />
          </span>
          <p className="text-sm font-medium break-words text-main">{title}</p>
          {children}
        </div>
        {action ? (
          <div className="flex shrink-0 flex-wrap items-center gap-1.5 @max-2xl:flex-row-reverse @max-2xl:justify-end @max-2xl:pl-4.75">
            {action}
          </div>
        ) : null}
      </div>
    </div>
  )
}

/** The column names over a sheet's rows, each at its column's left edge. */
export function ColumnNames({ className, children }: { className: string; children: ReactNode }) {
  return (
    <div
      className={cn(
        "min-h-9 items-center gap-x-6 px-5 type-meta whitespace-nowrap text-secondary",
        className,
      )}
    >
      {children}
    </div>
  )
}

/** The page's answer under its title: one sentence with its state, then facts beside it. */
export function PageState({
  health,
  sentence,
  children,
}: {
  health?: Health
  sentence?: ReactNode
  children?: ReactNode
}) {
  return (
    <div className="flex min-h-5 min-w-0 flex-wrap items-center gap-x-4 gap-y-1 type-body text-secondary">
      {sentence ? (
        <p className="flex min-w-0 items-center gap-2 font-medium text-main">
          {health ? <StatusDot health={health} /> : null}
          <span className="min-w-0">{sentence}</span>
        </p>
      ) : null}
      {children}
    </div>
  )
}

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
    <>
      <ul className="divide-y divide-v2-border">
        {(all ? items : items.slice(0, limit)).map((item) => (
          <li key={keyOf(item)}>{children(item)}</li>
        ))}
      </ul>
      {more > 0 ? (
        <button
          type="button"
          aria-expanded={all}
          onClick={() => setAll(!all)}
          className="flex h-11 w-full items-center gap-2 px-5 focus-inset type-body text-secondary hover:bg-v2-surface-hover hover:text-main"
        >
          <CaretDownIcon className={cn("size-3.5", all && "rotate-180")} aria-hidden="true" />
          {all ? t("services.showFewer") : t("common.more", more)}
        </button>
      ) : null}
    </>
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
