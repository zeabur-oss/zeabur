// What stands where there is nothing to show. A page or a tab is an EmptyPage; one section among
// others is a line of text.
import type { ReactNode } from "react"
import MagnifyingGlassIcon from "~icons/ph/magnifying-glass"

import { useT } from "@/i18n"
import type { Icon } from "@/lib/icon"
import { cn } from "@/lib/utils"
import { Button } from "@zeabur-oss/design-system/components/button"

/** The card of a page or a tab with nothing in it: what is missing, at most one sentence, and the
 * one next step when there is one. */
export function EmptyPage({
  icon: Glyph,
  title,
  text,
  framed,
  role,
  children,
}: {
  icon: Icon
  title: ReactNode
  text?: ReactNode
  /** Inside a frame that has a border of its own, such as the log's. */
  framed?: boolean
  role?: "status"
  /** The next step. Left out when the person may not take it. */
  children?: ReactNode
}) {
  return (
    <div
      data-slot="empty-page"
      role={role}
      className={cn(
        "flex w-full min-w-0 flex-col items-center justify-center gap-4 px-6 py-12 text-center",
        framed ? "h-full flex-1" : "rounded-xl border border-v2-border bg-card",
      )}
    >
      <span className="flex size-10 items-center justify-center rounded-lg border border-v2-border text-secondary">
        <Glyph aria-hidden="true" className="size-5" />
      </span>
      <div className="flex max-w-105 min-w-0 flex-col gap-1.5 text-balance">
        <p className="type-heading wrap-anywhere text-main">{title}</p>
        {text ? <p className="type-body wrap-anywhere text-secondary">{text}</p> : null}
      </div>
      {children}
    </div>
  )
}

/** A search or a filter that leaves nothing. */
export function NothingFound({
  title,
  query,
  framed,
  clear,
  onClear,
}: {
  title: string
  /** What was searched for, unless the title says it. */
  query?: string
  framed?: boolean
  /** The words on the button; "Clear search" without them. */
  clear?: string
  onClear: () => void
}) {
  const t = useT()
  const searched = query?.trim()
  return (
    <EmptyPage
      icon={MagnifyingGlassIcon}
      title={title}
      text={searched ? t("common.searchedFor", searched) : undefined}
      framed={framed}
    >
      <Button variant="outline" size="sm" onClick={onClear}>
        {clear ?? t("common.clearSearch")}
      </Button>
    </EmptyPage>
  )
}

/** One section with nothing in it, among others that have something. */
export function EmptyLine({
  className,
  children,
}: {
  /** The padding of the section's rows, where it is another. */
  className?: string
  children: ReactNode
}) {
  return <p className={cn("px-4 py-3 type-body text-secondary", className)}>{children}</p>
}
