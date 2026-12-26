import { useQuery } from "@tanstack/react-query"
import { getRouteApi, Link } from "@tanstack/react-router"
import { useState } from "react"
import ArrowLeftIcon from "~icons/ph/arrow-left"
import ArrowUpRightIcon from "~icons/ph/arrow-up-right"
import CopyIcon from "~icons/ph/copy"
import DotsThreeIcon from "~icons/ph/dots-three"
import ListMagnifyingGlassIcon from "~icons/ph/list-magnifying-glass"
import PencilSimpleIcon from "~icons/ph/pencil-simple"
import TrashIcon from "~icons/ph/trash"

import { isUnread, type Schemas } from "@/api/client"
import { traceQuery } from "@/api/queries"
import { DnsHint } from "@/components/domain-setup"
import { useGate, useGateReason } from "@/components/gate"
import { usePlanner } from "@/components/plan/planner"
import { useT } from "@/i18n"
import { copyText } from "@/lib/copy"
import { serviceLink } from "@/lib/place"
import type { DomainEntry } from "@/model/domains"
import type { stagedDomains } from "@/model/draft"
import { endpointsOf, hostUrl, routesOf, type Network, type Service } from "@/model/service"
import type { UptimeRange } from "@/model/uptime"
import { DomainCheck } from "@/routes/service/domain-check"
import { routeRef } from "@/routes/service/domain-drawer"
import { HostDialog } from "@/routes/service/domain-form"
import { PendingDomain, Targets } from "@/routes/service/domain-row"
import { DomainSettings } from "@/routes/service/domain-settings"
import { useDomainStates, type DomainState } from "@/routes/service/domain-states"
import { DomainStatus } from "@/routes/service/domain-status"

import { Button, buttonVariants } from "@zeabur-oss/design-system/components/button"
import { Card } from "@zeabur-oss/design-system/components/card"
import {
  Menu,
  MenuContent,
  MenuItem,
  MenuLabel,
  MenuSeparator,
  MenuTrigger,
} from "@zeabur-oss/design-system/components/menu"
import { Section } from "@zeabur-oss/design-system/components/section"

const page = getRouteApi("/projects/$project/services/$kind/$name")

interface Props {
  /** Whether the page is the open one: only then the domain is followed. */
  shown: boolean
  project: string
  service: Service
  network: Network
  entry: DomainEntry
  staged: ReturnType<typeof stagedDomains>
  suffixes?: string[]
}

/** One domain: how it stands, its regular check, and its settings. */
export function DomainPage(props: Props) {
  const { project, service, network, entry, staged, suffixes } = props
  const t = useT()
  const planner = usePlanner(project)
  const domains = useDomainStates(project, service, [entry], props.shown)
  const result = domains.of(entry)
  const unread = isUnread(domains.trace)
  const state = unread ? { ...result, route: undefined, waiting: undefined } : result
  const [range, setRange] = useState<UptimeRange>("7d")
  const owner = routesOf(network, service).find((r) => r.name === entry.ingress)
  const { host } = entry
  const edit = staged.edits.get(entry.key)
  const url = host && !host.includes("*") ? hostUrl({ host, https: entry.https }) : undefined
  return (
    <div className="flex min-w-0 flex-col gap-5">
      <Link
        {...serviceLink(project, service, { tab: "networking" })}
        className={buttonVariants({ variant: "ghost", className: "-ms-3 self-start" })}
      >
        <ArrowLeftIcon aria-hidden="true" data-icon="inline-start" />
        {t("tab.networking")}
      </Link>
      <header className="flex min-w-0 flex-wrap items-center justify-between gap-3">
        <DomainTitle entry={entry} network={network} service={service} />
        <div className="flex shrink-0 items-center gap-2">
          {url ? (
            <a
              href={url}
              target="_blank"
              rel="noreferrer noopener"
              className={buttonVariants({ variant: "secondary" })}
            >
              {t("domainPage.open")}
              <ArrowUpRightIcon aria-hidden="true" data-icon="inline-end" />
              <span className="sr-only"> {t("common.newTab")}</span>
            </a>
          ) : null}
          {host ? (
            <PageMenu {...props} host={host} owner={owner} state={state} plan={planner.plan} />
          ) : null}
        </div>
      </header>
      {edit ? (
        <Section id="domain-staged" title={t("domainPage.staged")}>
          <Card>
            <ul>
              <PendingDomain edit={edit} />
            </ul>
          </Card>
        </Section>
      ) : null}
      <DomainStatus
        unread={unread}
        project={project}
        service={service}
        host={host}
        url={url}
        owner={owner}
        state={state}
        suffixes={suffixes}
      />
      {url && host ? (
        <DomainCheck
          project={project}
          host={host}
          url={url}
          asksPassword={owner?.basicAuth != null}
          range={range}
          onRange={setRange}
        />
      ) : null}
      {owner ? (
        <DomainSettings
          project={project}
          service={service}
          route={owner}
          host={host}
          check={state.route?.domain ?? undefined}
          plan={planner.plan}
        />
      ) : null}
      {planner.dialog}
    </div>
  )
}

function DomainTitle({ entry, network, service }: Pick<Props, "entry" | "network" | "service">) {
  const t = useT()
  const { host } = entry
  return (
    <div className="flex min-w-0 flex-col gap-1">
      <h2 className="type-title wrap-anywhere text-main" translate={host ? "no" : undefined}>
        {host ?? t("net.anyHost")}
      </h2>
      <p className="flex flex-wrap gap-x-3 text-xs text-secondary empty:hidden">
        <Targets entry={entry} endpoints={endpointsOf(network, service)} />
      </p>
    </div>
  )
}

type MenuProps = Props & {
  host: string
  owner?: Schemas.Route
  state: DomainState
  plan: ReturnType<typeof usePlanner>["plan"]
}

function PageMenu(props: MenuProps) {
  const { project, service, host, owner, state, suffixes, plan } = props
  const t = useT()
  const [renaming, setRenaming] = useState(false)
  const navigate = page.useNavigate()
  const trace = useQuery(traceQuery(project, service.kind, service.name))
  const workload = { kind: service.kind, name: service.name }
  // The draft bar on Networking is where the edit waits.
  const toList = () => void navigate({ search: { tab: "networking" }, hash: "" })
  return (
    <>
      <Menu>
        <MenuTrigger
          render={
            <Button
              variant="secondary"
              icon
              aria-label={t("net.actionsFor", host)}
              data-testid="domain-menu"
            />
          }
        >
          <DotsThreeIcon aria-hidden="true" />
        </MenuTrigger>
        <MenuContent className="max-w-80">
          <MenuItem onClick={() => void copyText(host)}>
            <CopyIcon aria-hidden="true" />
            {t("net.menu.copy")}
          </MenuItem>
          {state.route?.domain?.dns === "pointsHere" && !state.route.domain.shared ? (
            <MenuItem onClick={() => state.onDns(true)}>
              <ListMagnifyingGlassIcon aria-hidden="true" />
              {t("domain.record")}
            </MenuItem>
          ) : null}
          <MenuSeparator />
          <EditItems
            {...props}
            onRename={() => setRenaming(true)}
            onRemove={() => {
              if (!owner) return
              plan({
                title: t("title.removeDomain", host),
                service: workload,
                changes: [{ op: "removeDomain", route: routeRef(owner), hostname: host }],
              })
              toList()
            }}
          />
        </MenuContent>
      </Menu>
      {renaming && owner ? (
        <HostDialog
          value={host}
          hint={(typed) => (
            <DnsHint host={typed} records={trace.data?.ingressRecords} suffixes={suffixes} />
          )}
          onCancel={() => setRenaming(false)}
          onReview={(to) => {
            plan({
              title: t("title.renameDomain", host, to),
              service: workload,
              changes: [{ op: "renameDomain", route: routeRef(owner), from: host, to }],
            })
            toList()
          }}
        />
      ) : null}
    </>
  )
}

/** What changes the domain itself. Removing it names the route it also deletes, when the domain is
 * all the route has. */
function EditItems({
  project,
  service,
  host,
  owner,
  staged,
  entry,
  onRename,
  onRemove,
}: MenuProps & { onRename: () => void; onRemove: () => void }) {
  const t = useT()
  const closed = useGateReason()(useGate(project, "changeDomains"))
  const tool = service.provenance.tool
  const reason = tool ? t("ops.managedEdit", tool) : closed
  const disabled = reason !== undefined || !owner || staged.edits.has(entry.key)
  const last = owner?.rules.every((rule) => rule.host === host)
  return (
    <>
      {reason ? <MenuLabel>{reason}</MenuLabel> : null}
      <MenuItem disabled={disabled} onClick={onRename}>
        <PencilSimpleIcon aria-hidden="true" />
        {t("net.menu.edit")}
      </MenuItem>
      <MenuItem tone="destructive" disabled={disabled} onClick={onRemove}>
        <TrashIcon aria-hidden="true" />
        {owner && last ? t("net.menu.removeWithRoute", owner.name) : t("net.menu.remove")}
      </MenuItem>
    </>
  )
}
