// What the security components found: the services to look at, the attacks they block, and the ones
// of them that can still be installed.
import { useQuery } from "@tanstack/react-query"
import { Link } from "@tanstack/react-router"
import { useState } from "react"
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
import { Group } from "@/components/group"
import { LoadingRows } from "@/components/page"
import { Problem } from "@/components/problem"
import { UnreadKinds } from "@/components/refused"
import { Entry, FoldedRows } from "@/components/section"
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
    <Group id="security-services" title={t("project.services")}>
      {stopped.map((id) => (
        <Entry
          key={id}
          health="fail"
          title={t(`findings.stopped.${id}`)}
          action={
            <Button variant="outline" size="sm" onClick={() => open(id)}>
              {t("crowdsec.open")}
            </Button>
          }
        >
          <p className="text-pretty text-secondary">{t(`findings.stopped.${id}.why`)}</p>
        </Entry>
      ))}
      {items.length > 0 ? (
        <FoldedRows items={items} limit={SHOWN} keyOf={keyOf}>
          {(item) => <ServiceRow item={item} />}
        </FoldedRows>
      ) : errors.length + stopped.length === 0 ? (
        <EmptyLine className="px-5">
          {t(absent ? "findings.absent" : waiting ? "findings.waiting" : "findings.none")}
        </EmptyLine>
      ) : null}
      {errors.length > 0 ? (
        <div className="flex flex-col gap-2 px-5 py-4 type-body">
          <UnreadKinds errors={errors} />
          <p className="text-secondary">{t("findings.ownServices")}</p>
        </div>
      ) : null}
      {scans.scannedAt ? (
        <p className="px-5 py-3 type-meta text-secondary">
          {t("findings.scanned", scans.services)}
          <Ago iso={scans.scannedAt} />
        </p>
      ) : null}
    </Group>
  )
}

function ServiceRow({ item }: { item: Schemas.ServiceFindings }) {
  const { namespace, workload, pod } = item
  const [open, setOpen] = useState(false)
  const row = (
    <>
      <span className="flex min-w-0 flex-1 flex-col gap-0.5">
        <span className="flex min-w-0 flex-wrap items-baseline gap-x-2" translate="no">
          <span className="font-medium break-all text-main">{workload?.name ?? pod}</span>
          <span className="type-meta text-secondary">{namespace}</span>
        </span>
        <span className="type-meta text-secondary">
          <FindingsLine findings={item} />
        </span>
      </span>
      <CaretRightIcon aria-hidden="true" className="size-3.5 shrink-0 text-secondary" />
    </>
  )
  const look =
    "flex min-h-14 w-full items-center gap-3 px-5 py-2.5 text-left type-body focus-inset hover:bg-v2-surface-hover"
  // A pod of no service has no page.
  if (!workload)
    return (
      <>
        <button type="button" onClick={() => setOpen(true)} className={look}>
          {row}
        </button>
        {open ? (
          <PodAlertsDrawer project={namespace} pod={pod ?? ""} onClose={() => setOpen(false)} />
        ) : null}
      </>
    )
  return (
    <Link {...serviceLink(namespace, workload, { tab: "findings" })} className={look}>
      {row}
    </Link>
  )
}

function Installable({ entries }: { entries: ComponentEntry[] }) {
  const t = useT()
  const summaryOf = useSummaryOf()
  const open = useOpenComponent()
  return (
    <Group id="security-installable" title={t("components.can")}>
      <ul className="divide-y divide-v2-border">
        {entries.map(({ component }) => (
          <li key={component.id} className="flex min-h-14 items-center gap-3 px-5 py-2.5 type-body">
            <div className="flex min-w-0 flex-1 flex-col gap-0.5">
              <span className="font-medium text-main" translate="no">
                {component.displayName}
              </span>
              <span className="type-meta text-pretty text-secondary">{summaryOf(component)}</span>
            </div>
            <Button variant="outline" size="sm" onClick={() => open(component.id)}>
              {t(component.unsupported ? "components.howToInstall" : "settings.installCommand")}
            </Button>
          </li>
        ))}
      </ul>
    </Group>
  )
}
