import { Button } from "@zeabur-oss/design-system/components/button"
import { TableHead } from "@zeabur-oss/design-system/components/table"
import CaretDownIcon from "~icons/ph/caret-down"
import CaretUpIcon from "~icons/ph/caret-up"
import CaretUpDownIcon from "~icons/ph/caret-up-down"

export function SortHeading({
  active,
  descending,
  label,
  className,
  onSort,
}: {
  active: boolean
  descending: boolean
  label: string
  className?: string
  onSort: () => void
}) {
  const SortIcon = active ? (descending ? CaretDownIcon : CaretUpIcon) : CaretUpDownIcon
  return (
    <TableHead
      className={className}
      aria-sort={active ? (descending ? "descending" : "ascending") : undefined}
    >
      <Button variant="ghost" onClick={onSort} className="-mx-3">
        {label}
        <SortIcon className={active ? undefined : "opacity-40"} aria-hidden="true" />
      </Button>
    </TableHead>
  )
}
