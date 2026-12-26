// The services this one works with: their names on Overview, the evidence on Networking.
import { Link } from "@tanstack/react-router"
import ArrowLeftIcon from "~icons/ph/arrow-left"
import ArrowRightIcon from "~icons/ph/arrow-right"

import { FactValue, OverviewFact } from "@/components/overview-card"
import { ServiceIcon } from "@/components/service-icon"
import { StatusDot, useStatusWord } from "@/components/status"
import { useT } from "@/i18n"
import { serviceLink } from "@/lib/place"
import { cn } from "@/lib/utils"
import { edgesOf, isDomainEdge, neighboursOf, otherEnd, type Edge } from "@/model/connections"
import { edgeText } from "@/model/evidence"
import { needsAttention, serviceId, statusOf, type Project, type Service } from "@/model/service"

import { buttonVariants } from "@zeabur-oss/design-system/components/button"
import { Card } from "@zeabur-oss/design-system/components/card"
import { ListRow } from "@zeabur-oss/design-system/components/list-row"
import { Section } from "@zeabur-oss/design-system/components/section"
import { listRowLinkVariants } from "@zeabur-oss/design-system/variants/list-row"

const SHOWN = 4

interface Relations {
  project: string
  service: Service
  services: Service[]
  edges: Edge[]
}

const relationsOf = ({ service, edges }: Pick<Relations, "service" | "edges">) =>
  neighboursOf(
    edges.filter((e) => !isDomainEdge(e)),
    service,
  )

/** What the service connects to, with its state, and what connects to it. */
export function RelatedFacts(relations: Relations) {
  const t = useT()
  const { upstream, downstream } = relationsOf(relations)
  return (
    <>
      <Names {...relations} label={t("connections.to")} of={downstream} direction="out" />
      <Names {...relations} label={t("connections.from")} of={upstream} direction="in" />
    </>
  )
}

function Names({
  project,
  service,
  services,
  label,
  of,
  direction,
}: Omit<Relations, "edges"> & { label: string; of: Edge[]; direction: "out" | "in" }) {
  const t = useT()
  const word = useStatusWord()
  if (of.length === 0) return null
  // One in trouble is never among those left out.
  const others = of
    .map((edge) => otherEnd(edge, direction, services))
    .map(({ id, service: other }) => {
      const status = other && direction === "out" ? statusOf(other) : undefined
      return { id, other, status, trouble: status !== undefined && needsAttention(status) }
    })
    .toSorted((a, b) => Number(b.trouble) - Number(a.trouble))
  const rest = others.length - SHOWN
  return (
    <OverviewFact label={label}>
      <FactValue>
        <span className="flex min-w-0 flex-wrap items-center gap-x-4 gap-y-1">
          {others.slice(0, SHOWN).map(({ id, other, status, trouble }) => (
            <span key={id} className="flex max-w-full min-w-0 items-center gap-2">
              {other ? (
                <Link
                  {...serviceLink(project, other)}
                  className="flex min-w-0 items-center gap-1.5 rounded font-medium hover:underline"
                  translate="no"
                >
                  <ServiceIcon service={other} size="sm" />
                  <span className="truncate">{other.name}</span>
                </Link>
              ) : (
                <span className="truncate type-mono" translate="no">
                  {id}
                </span>
              )}
              {status ? (
                <span className="flex shrink-0 items-center gap-1.5">
                  <StatusDot health={status.health} />
                  <span className={cn(!trouble && "sr-only")}>{word(status)}</span>
                </span>
              ) : null}
            </span>
          ))}
          {rest > 0 ? (
            <Link
              {...serviceLink(project, service, { tab: "networking" })}
              className="shrink-0 text-secondary hover:text-main hover:underline"
            >
              {t("common.more", rest)}
            </Link>
          ) : null}
        </span>
      </FactValue>
    </OverviewFact>
  )
}

/** Each relation with its evidence and the service whose variables it was read from. */
export function RelatedServices({
  project,
  service,
  data,
}: {
  project: string
  service: Service
  data: Project
}) {
  const t = useT()
  const { upstream, downstream } = relationsOf({ service, edges: edgesOf(data) })
  if (upstream.length + downstream.length === 0) return null
  const row = (edge: Edge, direction: "out" | "in") => {
    const { id, service: other } = otherEnd(edge, direction, data.services)
    const reader = data.services.find((s) => serviceId(s) === edge.from)
    const DirectionIcon = direction === "out" ? ArrowRightIcon : ArrowLeftIcon
    return (
      <ListRow
        as="div"
        key={edge.id}
        leading={<DirectionIcon className="text-tertiary" aria-hidden="true" />}
        title={
          <span className="flex min-w-0 flex-wrap items-center gap-x-2">
            {other ? (
              <Link
                {...serviceLink(project, other)}
                data-slot="row-link"
                className={listRowLinkVariants({
                  className: "flex min-w-0 items-center gap-1.5 hover:underline",
                })}
                translate="no"
              >
                <ServiceIcon service={other} size="sm" />
                <span className="truncate">{other.name}</span>
              </Link>
            ) : (
              <span className="type-mono wrap-anywhere" translate="no">
                {id}
              </span>
            )}
            <span className="type-meta text-secondary">
              {t(direction === "out" ? "connections.to" : "connections.from")}
            </span>
          </span>
        }
        description={
          <span className="flex flex-wrap gap-x-3">
            <span className="wrap-anywhere">{edgeText(edge, t)}</span>
            {edge.inferred ? <span>{t("edge.inferred")}</span> : null}
          </span>
        }
        actions={
          reader ? (
            <Link
              {...serviceLink(project, reader, { tab: "variables" })}
              aria-label={t("connections.variablesOf", reader.name)}
              className={buttonVariants({ variant: "ghost", className: "-me-3" })}
            >
              {t("connections.variables")}
            </Link>
          ) : null
        }
      />
    )
  }
  return (
    <Section id="related" title={t("connections.title")}>
      <Card>
        {downstream.map((edge) => row(edge, "out"))}
        {upstream.map((edge) => row(edge, "in"))}
      </Card>
    </Section>
  )
}
