import { Card } from "@zeabur-oss/design-system/components/card"
import { Empty } from "@zeabur-oss/design-system/components/empty"
// What stands where there is nothing to show. A page or a tab is an EmptyPage; one section among
// others is a line of text.
import type { ReactNode } from "react"
import MagnifyingGlassIcon from "~icons/ph/magnifying-glass"

import { useT } from "@/i18n"
import type { Icon } from "@/lib/icon"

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
  const empty = (
    <Empty
      data-slot="empty-page"
      role={role}
      icon={<Glyph aria-hidden="true" />}
      title={title}
      description={text}
      action={children}
      className={framed ? "h-full" : undefined}
    />
  )
  return framed ? empty : <Card>{empty}</Card>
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
      <Button variant="secondary" onClick={onClear}>
        {clear ?? t("common.clearSearch")}
      </Button>
    </EmptyPage>
  )
}

export { EmptyLine } from "@zeabur-oss/design-system/components/empty"
