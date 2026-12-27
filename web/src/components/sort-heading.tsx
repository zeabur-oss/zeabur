import CaretDownIcon from "~icons/ph/caret-down"
import CaretUpIcon from "~icons/ph/caret-up"
import CaretUpDownIcon from "~icons/ph/caret-up-down"
import { cn } from "@/lib/utils"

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
    <th
      className={cn(
        "px-3 py-2 text-left type-meta font-medium whitespace-nowrap text-muted-foreground shadow-rule",
        className,
      )}
      aria-sort={active ? (descending ? "descending" : "ascending") : undefined}
    >
      <button
        type="button"
        onClick={onSort}
        className="inline-flex items-center gap-1 rounded hover:text-foreground"
      >
        {label}
        <SortIcon className={cn("size-3", !active && "opacity-40")} aria-hidden="true" />
      </button>
    </th>
  )
}
