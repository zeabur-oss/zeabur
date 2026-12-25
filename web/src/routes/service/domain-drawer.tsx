import { useState, type ReactNode } from "react"

import type { Schemas } from "@/api/client"
import { ReviewWord } from "@/components/plan/draft"
import { FormDrawer, ReviewFooter, ReviewForm } from "@/components/plan/plan-drawer"
import type { PlanAsk } from "@/components/plan/planner"
import { useT } from "@/i18n"
import type { Service } from "@/model/service"

export interface DomainDrawerProps {
  project: string
  service: Service
  route: Schemas.Route
  /** Absent for an Ingress's rules for any host. */
  host?: string
  /** The page's planner: on a service the changes wait in its draft. */
  plan: (ask: PlanAsk) => boolean
  onClose: () => void
}

export const routeRef = (route: Schemas.Route): Schemas.RouteRef => ({
  kind: route.origin.kind as Schemas.RouteKind,
  name: route.name,
})

export const otherHosts = ({ route, host }: Pick<DomainDrawerProps, "route" | "host">) =>
  route.hostnames.filter((h) => h !== host)

/** Sends a form's changes to the draft unless something is wrong with them, and says so when nothing
 * changed. */
export function useReview(
  { service, plan, onClose }: DomainDrawerProps,
  { title, changes, wrong }: { title: string; changes: Schemas.Change[]; wrong: boolean },
) {
  const t = useT()
  const [tried, setTried] = useState(false)
  return {
    /** A review was asked for, so the fields say what is wrong. */
    tried,
    drawer: {
      note: tried && !wrong && changes.length === 0 ? t("domainAccess.nothing") : undefined,
      onClose,
      onReview: () => {
        setTried(true)
        if (wrong || changes.length === 0) return
        plan({ title, service: { kind: service.kind, name: service.name }, changes })
        onClose()
      },
    },
  }
}

/** One setting of a domain, in a drawer whose changes go to the draft. */
export function DomainDrawer({
  title,
  description,
  note,
  onReview,
  onClose,
  children,
}: {
  title: string
  description?: string
  /** Beside the buttons: why nothing was sent. */
  note?: string
  onReview: () => void
  onClose: () => void
  children: ReactNode
}) {
  return (
    <FormDrawer
      onClose={onClose}
      title={title}
      description={description}
      footer={
        <ReviewFooter onCancel={onClose} onReview={onReview} note={note} label={<ReviewWord />} />
      }
    >
      <ReviewForm onReview={onReview}>{children}</ReviewForm>
    </FormDrawer>
  )
}

/** The other domains a setting applies to, because they share the route. */
export function AlsoFor({ hosts }: { hosts: string[] }) {
  const t = useT()
  if (hosts.length === 0) return null
  return (
    <p className="type-meta text-secondary" data-testid="also-for">
      {t("domainPage.alsoFor", t("common.list", hosts))}
    </p>
  )
}
