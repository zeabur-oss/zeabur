import type { ComponentProps, ReactNode } from "react"

/** The rows of one Settings section: no box around them, a hairline above and between. */
export function SettingRows(props: ComponentProps<"div">) {
  return <div className="divide-y divide-v2-border border-t border-v2-border" {...props} />
}

/** One Settings row: label and hint on the left, the control on the right. */
export function SettingRow({
  label,
  description,
  align = "center",
  className = "",
  children,
}: {
  label: ReactNode
  description?: ReactNode
  align?: "center" | "start"
  className?: string
  children?: ReactNode
}) {
  return (
    <div
      className={`flex flex-col gap-3 py-4 sm:flex-row sm:gap-6 ${align === "center" ? "items-start sm:items-center" : "items-start"} ${className}`}
    >
      <div className="min-w-0 flex-1">
        <div className="text-sm font-medium text-main">{label}</div>
        {description === undefined ? null : (
          <div className="mt-0.5 type-body text-secondary">{description}</div>
        )}
      </div>
      <div className="shrink-0">{children}</div>
    </div>
  )
}
