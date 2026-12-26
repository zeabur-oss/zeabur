// The first card of an Overview: how it stands and what to do, then its facts, one line each.
import type { ReactNode } from "react"
import CaretRightIcon from "~icons/ph/caret-right"

import { SwapText } from "@zeabur-oss/design-system/components/swap-text"
import {
  SummaryCardSince,
  SummaryCardStatus,
  SummaryCardWord,
} from "@zeabur-oss/design-system/components/summary-card"
import { useI18n, useT } from "@/i18n"
import { cn } from "@/lib/utils"
import type { Health } from "@/model/service"

export function OverviewCard({ children }: { children: ReactNode }) {
  return (
    <section className="min-w-0 overflow-hidden rounded-lg border border-main bg-card">
      {children}
    </section>
  )
}

/** One of the cards under the numbers: its name, what stands beside it, and its rows. */
export function OverviewPart({
  id,
  title,
  aside,
  className,
  children,
}: {
  id: string
  title: string
  /** When it was, or the link to the rest. */
  aside?: ReactNode
  className?: string
  children: ReactNode
}) {
  return (
    <section
      id={id}
      aria-labelledby={`${id}-title`}
      className={cn(
        "flex min-w-0 scroll-mt-4 flex-col overflow-hidden rounded-lg border border-main bg-card",
        className,
      )}
    >
      <header className="flex min-h-11 items-center justify-between gap-4 px-5 pt-2">
        <h3 id={`${id}-title`} className="min-w-0 truncate text-sm font-medium text-main">
          {title}
        </h3>
        {aside ? <div className="flex shrink-0 text-xs text-secondary">{aside}</div> : null}
      </header>
      <div className="flex min-w-0 flex-1 flex-col">{children}</div>
    </section>
  )
}

export function OverviewState({
  health,
  word,
  since,
  actions,
  children,
}: {
  /** With `word`, where the page's bar does not say the state. */
  health?: Health
  word?: string
  /** One line: since when, or why. */
  since?: ReactNode
  /** Two buttons at most. */
  actions?: ReactNode
  /** Under the line: progress, or what else needs a look. */
  children?: ReactNode
}) {
  const t = useT()
  return (
    <section
      aria-label={t("overview.status")}
      aria-live="polite"
      className="flex flex-wrap items-start justify-between gap-x-6 gap-y-4 px-5 py-5"
    >
      <div className="min-w-0 flex-1 basis-60">
        {health && word ? (
          <SummaryCardStatus tone={health}>
            <SummaryCardWord>
              <SwapText>{word}</SwapText>
            </SummaryCardWord>
          </SummaryCardStatus>
        ) : null}
        {since ? <SummaryCardSince>{since}</SummaryCardSince> : null}
        {children}
      </div>
      <div className="flex flex-wrap items-center gap-2 empty:hidden">{actions}</div>
    </section>
  )
}

export function OverviewFacts({ children }: { children: ReactNode }) {
  const { locale } = useI18n()
  return (
    <dl
      className={cn(
        "divide-y divide-main border-t border-main first:border-t-0 empty:hidden",
        labelled[locale].list,
      )}
    >
      {children}
    </dl>
  )
}

/** English names a fact in more letters than Chinese does, so on a phone the name goes above. */
const inColumns = {
  list: "fact-columns",
  row: "col-span-2 grid grid-cols-subgrid",
  label: "min-w-16",
}
const labelled = {
  en: { list: "", row: "flex flex-col @md:flex-row @md:gap-4", label: "@md:w-fact-label" },
  "zh-TW": inColumns,
  "zh-CN": inColumns,
}

export function OverviewFact({ label, children }: { label: ReactNode; children: ReactNode }) {
  const { locale } = useI18n()
  const { row, label: width } = labelled[locale]
  return (
    <div className={cn("min-w-0 px-5 py-2", row)}>
      <dt className={cn("shrink-0 py-1 text-sm text-secondary", width)}>{label}</dt>
      <dd className="flex max-w-full min-w-0 flex-1 flex-col items-start gap-0.5">{children}</dd>
    </div>
  )
}

/** A fact's value that leads nowhere, with its buttons beside it. */
export function FactValue({ children }: { children: ReactNode }) {
  return (
    <span className="flex min-h-7 max-w-full min-w-0 items-center gap-2 text-sm text-main">
      {children}
    </span>
  )
}

/** One line that opens the tab where the rest is. */
export function LineButton({
  onClick,
  label,
  children,
}: {
  onClick: () => void
  /** Where the line itself does not say what it is about. */
  label?: string
  children: ReactNode
}) {
  return (
    <button
      type="button"
      onClick={onClick}
      aria-label={label}
      className="-mx-1.5 flex min-w-0 items-center gap-2 rounded-md px-1.5 py-1 text-left text-sm text-main transition-colors hover:bg-v2-surface-hover"
    >
      {children}
      <CaretRightIcon aria-hidden="true" className="size-3.5 shrink-0 text-secondary" />
    </button>
  )
}
