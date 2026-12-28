// The page of a form that deploys: the fields on the left, what they make and the button beside
// them, stacked in that order on a narrow screen.
import type { ReactNode } from "react"

import { useManyServers } from "@/components/many-servers"
import { useT } from "@/i18n"

export function DeployLayout({ aside, children }: { aside: ReactNode; children: ReactNode }) {
  return (
    <div className="@container">
      <div className="overview-columns">
        <div className="flex min-w-0 flex-col gap-4">{children}</div>
        <div className="flex min-w-0 flex-col gap-4">{aside}</div>
      </div>
    </div>
  )
}

export const FieldCard = ({ children }: { children: ReactNode }) => (
  <div className="flex min-w-0 flex-col gap-5 rounded-xl border border-v2-border bg-card p-5">
    {children}
  </div>
)

export interface Made {
  name: string
  detail: string
}

/** What the deploy makes, and what to know about it. */
export function WillBeCreated({
  items,
  notes = [],
  choosesServers = false,
}: {
  items: readonly Made[]
  notes?: readonly string[]
  /** Its settings can limit it to chosen servers. */
  choosesServers?: boolean
}) {
  const t = useT()
  const placed = useManyServers()
    ? [t(choosesServers ? "deploy.server.settings" : "deploy.server")]
    : []
  return (
    <section
      aria-labelledby="will-be-created"
      className="overflow-hidden rounded-xl border border-v2-border bg-card"
    >
      <h2
        id="will-be-created"
        className="border-b border-v2-border bg-v2-surface-hover px-5 py-2.5 type-body font-medium text-secondary"
      >
        {t("deploy.willBeCreated")}
      </h2>
      <ul className="divide-y divide-v2-border">
        {items.map((item) => (
          <li key={item.name} className="flex flex-col gap-0.5 px-5 py-3">
            <span className="text-sm font-medium wrap-anywhere text-main" translate="no">
              {item.name}
            </span>
            <span className="type-body text-secondary">{item.detail}</span>
          </li>
        ))}
      </ul>
      {[...placed, ...notes].map((note) => (
        <p key={note} className="border-t border-v2-border px-5 py-3 type-body text-secondary">
          {note}
        </p>
      ))}
    </section>
  )
}

/** A link under the button of a form. */
export const quietLink = "type-body text-secondary hover:text-main"

export function LinkButton({ onClick, children }: { onClick: () => void; children: ReactNode }) {
  return (
    <button type="button" onClick={onClick} className={quietLink}>
      {children}
    </button>
  )
}
