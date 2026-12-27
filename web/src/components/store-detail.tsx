import { Section } from "@zeabur-oss/design-system/components/section"
import { Card } from "@zeabur-oss/design-system/components/card"
import { Button } from "@zeabur-oss/design-system/components/button"
// Parts of the pages of what an operator runs: databases and object storage.
import CaretRightIcon from "~icons/ph/caret-right"

import { EventList } from "@/components/events"
import { useT } from "@/i18n"
import { isWarning, type Event } from "@/model/service"

export function Warnings({ events, onEvents }: { events: Event[]; onEvents: () => void }) {
  const t = useT()
  const warnings = events.filter(isWarning)
  if (warnings.length === 0) return null
  return (
    <Section
      title={t("overview.warnings")}
      action={
        <Button variant="ghost" className="-me-3" type="button" onClick={onEvents}>
          {t("common.all")}
          <CaretRightIcon className="size-3.5" aria-hidden="true" />
        </Button>
      }
    >
      <Card>
        <EventList events={warnings} limit={3} compact plain />
      </Card>
    </Section>
  )
}
