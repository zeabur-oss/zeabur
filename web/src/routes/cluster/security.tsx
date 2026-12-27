// What the security components found: the services to look at, the attacks they block, and the ones
// of them that can still be installed.
import { listRowLinkVariants } from "@zeabur-oss/design-system/variants/list-row"
import { ListRow } from "@zeabur-oss/design-system/components/list-row"
import { CardBody, Card } from "@zeabur-oss/design-system/components/card"
import { Section } from "@zeabur-oss/design-system/components/section"
import { FoldedRows } from "@/components/folded"
import { StatusDot } from "@/components/status"
import { useQuery } from "@tanstack/react-query"
import { Link } from "@tanstack/react-router"
import { useId, useState } from "react"
import CaretRightIcon from "~icons/ph/caret-right"

import { isStatus, isUnread, type Schemas } from "@/api/client"
import { clusterSecurityQuery } from "@/api/queries"
import { PodAlertsDrawer } from "@/components/alert-details"
import { Ago } from "@/components/bits"
import { useComponentEntries, useSummaryOf } from "@/components/component-entries"
import { useOpenComponent } from "@/components/component-installs"
import { BlockAttacks } from "@/components/crowdsec"
import { EmptyLine } from "@/components/empty-page"
import { FindingsLine } from "@/components/findings"
import { LoadingRows } from "@/components/page"
import { Problem } from "@/components/problem"
import { UnreadKinds } from "@/components/refused"
import { useT } from "@/i18n"
import { serviceLink } from "@/lib/place"
import { type ComponentEntry, installableOf, securityComponents } from "@/model/component-list"
import { sourceState } from "@/model/findings"
import { ClusterFrame } from "@/routes/cluster/frame"
import { Button } from "@zeabur-oss/design-system/components/button"

const SHOWN = 10

export function SecurityPage() {
  const t = useT()
  const security = useQuery(clusterSecurityQuery)
  const components = useComponentEntries()
  return (
    <ClusterFrame tab="security">
      {isUnread(security) ? (
        <Problem error={security.error} />
      ) : security.data && (components.entries ?? components.error) ? (
        <>
          <Services data={security.data} stopped={stoppedOf(components.entries ?? [])} />
          <Components {...components} />
        </>
      ) : (
        <LoadingRows label={t("common.loading")} rows={6} />
      )}
    </ClusterFrame>
  )
}

/** The checks of services that are installed and do not run. */
const checks = ["falco", "trivy-operator"] as const
const stoppedOf = (entries: ComponentEntry[]) =>
  checks.filter((id) =>
    entries.some(({ component, installed }) => component.id === id && installed?.word === "down"),
  )

/** Only cluster administrators see what is installed; for anyone else CrowdSec itself answers. */
function Components({ entries, error }: ReturnType<typeof useComponentEntries>) {
  const missing = installableOf(entries ?? []).filter(({ component }) =>
    securityComponents.includes(component.id),
  )
  const installed = entries && !missing.some(({ component }) => component.id === "crowdsec")
  return (
    <>
      <BlockAttacks installed={installed} />
      {missing.length > 0 ? <Installable entries={missing} /> : null}
      {error && !isStatus(error, 403) ? <Problem error={error} /> : null}
    </>
  )
}

const keyOf = ({ namespace, workload, pod }: Schemas.ServiceFindings) =>
  [namespace, workload?.kind ?? "Pod", workload?.name ?? pod].join("/")

function Services({
  data: { items, scans, alerts },
  stopped,
}: {
  data: Schemas.ClusterSecurity
  stopped: ReturnType<typeof stoppedOf>
}) {
  const t = useT()
  const open = useOpenComponent()
  const states = [sourceState(scans), sourceState(alerts)]
  const absent = states.every((state) => state === "absent")
  const errors = [scans, alerts].flatMap(({ error, errors: some }) =>
    error && error.code !== 404 ? [error, ...some] : some,
  )
  const waiting = states[0] === "read" && !scans.scannedAt
  return (
    <Section id="security-services" title={t("project.services")}>
      <Card>
        {stopped.map((id) => (
          <ListRow
            as="div"
            key={id}
            leading={<StatusDot health="fail" />}
            title={t(`findings.stopped.${id}`)}
            actions={
              <Button variant="secondary" onClick={() => open(id)}>
                {t("crowdsec.open")}
              </Button>
            }
            description={
              <p className="text-pretty text-secondary">{t(`findings.stopped.${id}.why`)}</p>
            }
          />
        ))}
        {items.length > 0 ? (
          <FoldedRows items={items} limit={SHOWN} keyOf={keyOf}>
            {(item) => <ServiceRow item={item} />}
          </FoldedRows>
        ) : errors.length + stopped.length === 0 ? (
          <EmptyLine>
            {t(absent ? "findings.absent" : waiting ? "findings.waiting" : "findings.none")}
          </EmptyLine>
        ) : null}
        {errors.length > 0 ? (
          <CardBody>
            <div className="flex flex-col gap-2 type-body">
              <UnreadKinds errors={errors} />
              <p className="text-secondary">{t("findings.ownServices")}</p>
            </div>
          </CardBody>
        ) : null}
        {scans.scannedAt ? (
          <CardBody>
            <div className="type-meta text-secondary">
              {t("findings.scanned", scans.services)}
              <Ago iso={scans.scannedAt} />
            </div>
          </CardBody>
        ) : null}
      </Card>
    </Section>
  )
}

function ServiceRow({ item }: { item: Schemas.ServiceFindings }) {
  const { namespace, workload, pod } = item
  const [open, setOpen] = useState(false)
  const id = useId()
  const label = id + "-name " + id + "-findings"
  const name = (
    <span
      id={id + "-name"}
      className="flex min-w-0 flex-wrap items-baseline gap-x-2"
      translate="no"
    >
      <span className="break-all">{workload?.name ?? pod}</span>
      <span className="type-meta text-secondary">{namespace}</span>
    </span>
  )
  return (
    <>
      <ListRow
        title={
          workload ? (
            <Link
              {...serviceLink(namespace, workload, { tab: "findings" })}
              data-slot="row-link"
              aria-labelledby={label}
              className={listRowLinkVariants()}
            >
              {name}
            </Link>
          ) : (
            <button
              type="button"
              aria-labelledby={label}
              onClick={() => setOpen(true)}
              className={listRowLinkVariants()}
            >
              {name}
            </button>
          )
        }
        description={
          <span id={id + "-findings"}>
            <FindingsLine findings={item} />
          </span>
        }
        meta={<CaretRightIcon aria-hidden="true" className="size-4 text-secondary" />}
      />
      {open ? (
        <PodAlertsDrawer project={namespace} pod={pod ?? ""} onClose={() => setOpen(false)} />
      ) : null}
    </>
  )
}

function Installable({ entries }: { entries: ComponentEntry[] }) {
  const t = useT()
  const summaryOf = useSummaryOf()
  const open = useOpenComponent()
  return (
    <Section id="security-installable" title={t("components.can")}>
      <Card>
        <ul>
          {entries.map(({ component }) => (
            <ListRow
              key={component.id}
              title={<span translate="no">{component.displayName}</span>}
              description={summaryOf(component)}
              actions={
                <Button variant="secondary" onClick={() => open(component.id)}>
                  {t(component.unsupported ? "components.howToInstall" : "settings.installCommand")}
                </Button>
              }
            />
          ))}
        </ul>
      </Card>
    </Section>
  )
}
