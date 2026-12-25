import type { ReactNode } from "react"

/** The card of a file manager: the toolbar, the places beside what is open, and a line under it. */
export function FilesFrame({
  toolbar,
  sidebar,
  footer,
  children,
}: {
  toolbar?: ReactNode
  sidebar?: ReactNode
  footer?: ReactNode
  children: ReactNode
}) {
  return (
    <div className="overflow-hidden rounded-lg border border-main bg-card">
      {toolbar}
      <div className="flex h-144">
        {sidebar}
        <div className="flex min-w-0 flex-1 flex-col">
          {children}
          {footer}
        </div>
      </div>
    </div>
  )
}

export const toolbarRow = "flex flex-wrap items-center gap-2 border-b border-main p-2"
