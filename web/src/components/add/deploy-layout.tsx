import { Button } from "@zeabur-oss/design-system/components/button"
import { ListRow } from "@zeabur-oss/design-system/components/list-row"
import { Card, CardBody } from "@zeabur-oss/design-system/components/card"
// The page of a form that deploys: the fields on the left, what they make and the button beside
// them, stacked in that order on a narrow screen.
import type { ReactNode } from "react"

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
  <Card>
    <CardBody>
      <div className="flex flex-col gap-5">{children}</div>
    </CardBody>
  </Card>
)
export interface Made {
  name: string
  detail: string
}

/** What the deploy makes, and what to know about it. */
export function WillBeCreated({
  items,
  notes = [],
}: {
  items: readonly Made[]
  notes?: readonly string[]
}) {
  const t = useT()
  return (
    <section aria-labelledby="will-be-created">
      <Card title={<h2 id="will-be-created">{t("deploy.willBeCreated")}</h2>}>
        <ul>
          {items.map((item) => (
            <ListRow
              key={item.name}
              title={<span translate="no">{item.name}</span>}
              description={item.detail}
            />
          ))}
        </ul>
        {notes.map((note) => (
          <CardBody key={note}>
            <p className="type-body text-secondary">{note}</p>
          </CardBody>
        ))}
      </Card>
    </section>
  )
}

/** A link under the button of a form. */
export const quietLink = "type-body text-secondary hover:text-main"

export function LinkButton({ onClick, children }: { onClick: () => void; children: ReactNode }) {
  return (
    <Button variant="ghost" className="-ms-3" onClick={onClick}>
      {children}
    </Button>
  )
}
