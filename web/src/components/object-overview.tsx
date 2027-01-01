// An object's status and events, the way `kubectl describe` lists them.
import { useQuery } from "@tanstack/react-query"
import { Link } from "@tanstack/react-router"
import type { ReactNode } from "react"
import CaretRightIcon from "~icons/ph/caret-right"

import { isUnread } from "@/api/client"
import { objectEventsQuery } from "@/api/queries/events"
import { type ObjectAddress } from "@/api/queries/objects"
import { Ago } from "@/components/bits"
import { EventList } from "@/components/events"
import { LoadingRows } from "@/components/page"
import { Problem } from "@/components/problem"
import { ServiceStatus, StatusDot } from "@/components/status"
import { YamlBlock } from "@/components/yaml"
import {
  Collapsible,
  CollapsibleContent,
  CollapsibleTrigger,
} from "@zeabur-oss/design-system/components/collapsible"
import { useT } from "@/i18n"
import { kindName } from "@/i18n/kind-name"
import { serviceLink } from "@/lib/place"
import { toYaml } from "@/lib/yaml-out"
import { statusOf, type Service } from "@/model/service"
import {
  conditionHealth,
  statusParts,
  type Condition,
  type StatusParts,
} from "@/model/object-status"

export function ObjectOverview({
  project,
  address,
  kind,
  status,
  failed,
  controls = [],
}: {
  project: string
  address: ObjectAddress
  kind: string
  status?: Record<string, unknown> | null
  /** The type of the condition the server's readiness names as the failure. */
  failed?: string | null
  /** The workloads it controls, such as the Job a backup runs in. */
  controls?: Service[]
}) {
  const t = useT()
  const parts = statusParts(status)
  return (
    <div className="flex flex-col gap-6">
      {parts.conditions.length > 0 ? (
        <Section id="object-conditions" title={t("object.conditions")}>
          <ol className="flex flex-col" aria-labelledby="object-conditions">
            {parts.conditions.map((condition) => (
              <ConditionRow key={condition.type} condition={condition} failed={failed} />
            ))}
          </ol>
        </Section>
      ) : null}
      <StatusSection parts={parts} name={address.name} />
      <Controls project={project} controls={controls} />
      {address.resource === "events" ? null : (
        <Section id="object-events" title={t("project.events")}>
          <ObjectEvents project={project} kind={kind} name={address.name} />
        </Section>
      )}
    </div>
  )
}

/** The status fields an object reports besides its conditions, or that it reports none. */
function StatusSection({ parts, name }: { parts: StatusParts; name: string }) {
  const t = useT()
  const reported = parts.conditions.length > 0 || parts.fields.length > 0 || parts.nested
  return !reported ? (
    <Section id="object-status" title={t("object.status")}>
      <p className="py-3 text-sm text-muted-foreground">{t("object.noStatus")}</p>
    </Section>
  ) : parts.fields.length > 0 || parts.nested ? (
    <Section id="object-status" title={t("object.status")}>
      <div className="flex flex-col gap-3 border-t border-rule pt-3">
        {parts.fields.length > 0 ? (
          <dl className="grid grid-cols-pairs gap-x-6 gap-y-1.5 text-sm">
            {parts.fields.map(([key, value]) => (
              <div key={key} className="contents">
                <dt className="font-mono text-muted-foreground" translate="no">
                  {key}
                </dt>
                <dd className="min-w-0 font-mono break-all" translate="no">
                  {value}
                </dd>
              </div>
            ))}
          </dl>
        ) : null}
        {parts.nested ? (
          <Collapsible>
            <CollapsibleTrigger variant="disclosure">
              <CaretRightIcon aria-hidden="true" />
              {t("object.moreStatus", Object.keys(parts.nested).join(", "))}
            </CollapsibleTrigger>
            <CollapsibleContent>
              <YamlBlock
                yaml={toYaml([parts.nested])}
                label={t("object.statusLabel", name)}
                className="mt-2"
              />
            </CollapsibleContent>
          </Collapsible>
        ) : null}
      </div>
    </Section>
  ) : null
}

/** The workloads an object controls, such as the Job a backup runs in. */
function Controls({ project, controls }: { project: string; controls: Service[] }) {
  const t = useT()
  if (controls.length === 0) return null
  return (
    <Section id="object-controls" title={t("object.controls")}>
      <ul className="flex flex-col" aria-labelledby="object-controls">
        {controls.map((service) => (
          <li
            key={`${service.kind}/${service.name}`}
            className="flex items-center gap-2.5 border-t border-rule py-2.5 text-sm"
          >
            <Link
              {...serviceLink(project, service)}
              className="min-w-0 truncate type-mono hover:underline"
              translate="no"
            >
              {service.name}
            </Link>
            <span className="shrink-0 type-meta text-muted-foreground">
              {kindName(t, service.kind)}
            </span>
            <ServiceStatus status={statusOf(service)} size="sm" className="ml-auto shrink-0" />
          </li>
        ))}
      </ul>
    </Section>
  )
}

function Section({ id, title, children }: { id: string; title: string; children: ReactNode }) {
  return (
    <section className="flex flex-col gap-2" aria-labelledby={id}>
      <h3 id={id} className="type-meta font-medium text-muted-foreground">
        {title}
      </h3>
      {children}
    </section>
  )
}

function ConditionRow({ condition, failed }: { condition: Condition; failed?: string | null }) {
  return (
    <li className="grid grid-cols-event gap-x-3 border-t border-rule py-3">
      <StatusDot health={conditionHealth(condition, failed)} className="mt-1.5" />
      <div className="flex min-w-0 flex-col gap-0.5">
        <div className="flex min-w-0 flex-wrap items-baseline gap-x-2 text-sm" translate="no">
          <span className="font-semibold">{condition.type}</span>
          <span className="type-meta text-muted-foreground">{condition.status}</span>
          {condition.reason ? (
            <span className="min-w-0 truncate type-mono text-muted-foreground">
              {condition.reason}
            </span>
          ) : null}
        </div>
        {condition.message ? (
          <p className="text-sm break-words text-muted-foreground">{condition.message}</p>
        ) : null}
      </div>
      <Ago iso={condition.lastTransitionTime} className="type-meta text-muted-foreground" />
    </li>
  )
}

function ObjectEvents({ project, kind, name }: { project: string; kind: string; name: string }) {
  const t = useT()
  const events = useQuery(objectEventsQuery(project, kind, name))
  if (events.isPending) return <LoadingRows label={t("common.loading")} rows={3} />
  if (isUnread(events))
    return <Problem error={events.error} what={t("refused.see", t("project.events"))} />
  return <EventList events={events.data} oneObject />
}
