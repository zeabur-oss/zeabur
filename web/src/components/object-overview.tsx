import { Card } from "@zeabur-oss/design-system/components/card"
import { listRowLinkVariants } from "@zeabur-oss/design-system/variants/list-row"
import { Facts, Fact } from "@zeabur-oss/design-system/components/facts"
import { ListRow } from "@zeabur-oss/design-system/components/list-row"
import { Section } from "@zeabur-oss/design-system/components/section"
// An object's status and events, the way `kubectl describe` lists them.
import { useQuery } from "@tanstack/react-query"
import { Link } from "@tanstack/react-router"

import { isUnread } from "@/api/client"
import { objectEventsQuery, type ObjectAddress } from "@/api/queries"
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
import { statusOf, type Service } from "@/model/service"
import {
  conditionHealth,
  statusParts,
  toYaml,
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
        <Section level={3} id="object-conditions" title={t("object.conditions")}>
          <Card>
            <ol className="flex flex-col" aria-labelledby="object-conditions">
              {parts.conditions.map((condition) => (
                <ConditionRow key={condition.type} condition={condition} failed={failed} />
              ))}
            </ol>
          </Card>
        </Section>
      ) : null}
      <StatusSection parts={parts} name={address.name} />
      <Controls project={project} controls={controls} />
      {address.resource === "events" ? null : (
        <Section level={3} id="object-events" title={t("project.events")}>
          <Card>
            <ObjectEvents project={project} kind={kind} name={address.name} />
          </Card>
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
    <Section level={3} id="object-status" title={t("object.status")}>
      <p className="py-3 text-sm text-secondary">{t("object.noStatus")}</p>
    </Section>
  ) : parts.fields.length > 0 || parts.nested ? (
    <Section level={3} id="object-status" title={t("object.status")}>
      <Card>
        {parts.fields.length > 0 ? (
          <Facts>
            {parts.fields.map(([key, value]) => (
              <Fact
                key={key}
                label={
                  <span className="font-mono" translate="no">
                    {key}
                  </span>
                }
              >
                <span className="font-mono break-all" translate="no">
                  {value}
                </span>
              </Fact>
            ))}
          </Facts>
        ) : null}
        {parts.nested ? (
          <Collapsible>
            <CollapsibleTrigger variant="disclosure">
              {t("object.moreStatus", Object.keys(parts.nested).join(", "))}
            </CollapsibleTrigger>
            <CollapsibleContent>
              <YamlBlock
                yaml={toYaml(parts.nested)}
                label={t("object.statusLabel", name)}
                className="mt-2"
              />
            </CollapsibleContent>
          </Collapsible>
        ) : null}
      </Card>
    </Section>
  ) : null
}

/** The workloads an object controls, such as the Job a backup runs in. */
function Controls({ project, controls }: { project: string; controls: Service[] }) {
  const t = useT()
  if (controls.length === 0) return null
  return (
    <Section level={3} id="object-controls" title={t("object.controls")}>
      <Card>
        <ul className="flex flex-col" aria-labelledby="object-controls">
          {controls.map((service) => (
            <ListRow
              key={`${service.kind}/${service.name}`}
              title={
                <Link
                  {...serviceLink(project, service)}
                  data-slot="row-link"
                  className={listRowLinkVariants()}
                  translate="no"
                >
                  {service.name}
                </Link>
              }
              description={kindName(t, service.kind)}
              meta={<ServiceStatus status={statusOf(service)} />}
            />
          ))}
        </ul>
      </Card>
    </Section>
  )
}

function ConditionRow({ condition, failed }: { condition: Condition; failed?: string | null }) {
  return (
    <ListRow
      leading={<StatusDot health={conditionHealth(condition, failed)} />}
      title={
        <div className="flex min-w-0 flex-wrap items-baseline gap-x-2 text-sm" translate="no">
          <span className="font-semibold">{condition.type}</span>
          <span className="type-meta text-secondary">{condition.status}</span>
          {condition.reason ? (
            <span className="min-w-0 truncate type-mono text-secondary">{condition.reason}</span>
          ) : null}
        </div>
      }
      description={condition.message}
      meta={<Ago iso={condition.lastTransitionTime} />}
    />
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
