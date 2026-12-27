import { Link } from "@tanstack/react-router"
import { lazy, Suspense, useState, type ReactNode } from "react"
import CaretRightIcon from "~icons/ph/caret-right"
import CaretUpDownIcon from "~icons/ph/caret-up-down"

import type { Schemas } from "@/api/client"
import { networkPresetsQuery, queryClient } from "@/api/queries"
import { FilterField } from "@/components/filter-field"
import { GateTip, useGate, useHereGate } from "@/components/gate"
import type { PlanAsk } from "@/components/plan/planner"
import { StatusPill } from "@/components/status"
import { useT, type Translate } from "@/i18n"
import { objectKey } from "@/lib/objects"
import {
  byRules,
  filterPeers,
  leadOf,
  namesShown,
  reachSummary,
  sharedRules,
  showsRules,
  type Lead,
  type Peer,
  type PeerGroup,
} from "@/model/reach"
import type { Health, Service } from "@/model/service"

import { Button } from "@zeabur-oss/design-system/components/button"
import { Card, CardRow } from "@zeabur-oss/design-system/components/card"
import {
  Collapsible,
  CollapsibleTrigger,
  CollapsibleContent,
} from "@zeabur-oss/design-system/components/collapsible"
import { Drawer } from "@zeabur-oss/design-system/components/drawer"
import { Facts, Fact } from "@zeabur-oss/design-system/components/facts"
import { ListRow } from "@zeabur-oss/design-system/components/list-row"
import { Menu, MenuContent, MenuItem, MenuTrigger } from "@zeabur-oss/design-system/components/menu"
import { Section } from "@zeabur-oss/design-system/components/section"
import {
  Table,
  TableBody,
  TableCell,
  TableHead,
  TableHeader,
  TableRow,
} from "@zeabur-oss/design-system/components/table"

type Access = Schemas.NetworkPolicyAccess

const EgressLimitDrawer = lazy(() => import("@/routes/service/egress-limit-drawer"))

const health: Record<Access, Health> = { allowed: "ok", limited: "warn", blocked: "fail" }

function AccessPill({ access, children }: { access: Access; children?: ReactNode }) {
  const t = useT()
  return (
    <StatusPill health={health[access]}>
      {t(`reach.${access}`)}
      {children}
    </StatusPill>
  )
}

/** A rule's name, opening it on the Objects page. */
function RuleLink({ project, name }: { project: string; name: string }) {
  return (
    <Link
      to="/projects/$project/objects"
      params={{ project }}
      search={{
        object: objectKey({
          group: "networking.k8s.io",
          version: "v1",
          resource: "networkpolicies",
          name,
        }),
      }}
      className="font-mono text-xs hover:underline"
      translate="no"
    >
      {name}
    </Link>
  )
}

/** The rules that decide a peer, each a link. */
function RuleLinks({ project, via }: { project: string; via: string[] }) {
  const t = useT()
  return via.map((name, i) => (
    <span key={name}>
      {i > 0 ? t("common.sep") : null}
      <RuleLink project={project} name={name} />
    </span>
  ))
}

/** The rules that decide every peer of a list, said once above it. */
function SharedRules({ project, via }: { project: string; via: string[] }) {
  const t = useT()
  if (via.length === 0) return null
  return (
    <p className="type-meta text-secondary">
      {t("reach.via")}
      {t("common.colon")}
      <RuleLinks project={project} via={via} />
    </p>
  )
}

/** Below `sm` a group opens in a drawer rather than in place. */
const narrow = () => window.matchMedia("(max-width: 39.99rem)").matches

export function Reachability({
  project,
  service,
  services,
  reach,
  policies,
  plan,
}: {
  project: string
  service: Service
  services: Service[]
  reach: Schemas.NetworkPolicyService
  policies: string[]
  plan: (ask: PlanAsk) => void
}) {
  const t = useT()
  const gate = useGate(project, "changeNetworkPolicies")
  const [problem, setProblem] = useState<string>()
  const [open, setOpen] = useState<Access>()
  const [drawer, setDrawer] = useState<"rules" | "pick" | Access>()
  const egress = useEgressLimit(project, service, reach)
  const name = (id: string) => services.find((s) => s.id === id)?.name ?? id.split("/").pop() ?? id
  const summary = reachSummary(reach, name)
  const choose = async (kind: string, from?: string) => {
    setProblem(undefined)
    try {
      const presets = await queryClient.query(
        networkPresetsQuery(project, `${service.kind}/${service.name}`),
      )
      const preset = presets.items.find((p) => p.kind === kind && (p.from ?? undefined) === from)
      setDrawer(undefined)
      if (!preset) {
        setProblem(t("reach.noLabels", service.name))
        return
      }
      plan({
        title: planTitle(t, kind, service.name, name(from ?? "")),
        changes: [{ op: "create", object: preset.object }],
        service: { kind: service.kind, name: service.name },
      })
    } catch (error) {
      setProblem(error instanceof Error ? error.message : String(error))
    }
  }
  const allow = (peer: Peer) => void choose("allow-from-service", peer.id)
  const closed = summary.groups.flatMap((g) => g.peers.filter((p) => p.canAllow))
  const rules = reach.selectedBy
  const via = showsRules(policies)
  const toggle = (access: Access) => {
    if (narrow()) setDrawer(access)
    else setOpen((was) => (was === access ? undefined : access))
  }

  return (
    <div className="flex min-w-0 flex-col gap-3">
      <Section
        id="net-rules"
        title={t("reach.title")}
        count={rules.length > 0 ? t("reach.rulesApply", rules.length) : undefined}
        action={
          !gate.open ? (
            <GateTip gate={gate}>
              <Button variant="secondary">
                {t("reach.addPolicy")}
                <CaretRightIcon aria-hidden="true" />
              </Button>
            </GateTip>
          ) : (
            <Menu>
              <MenuTrigger render={<Button variant="secondary" data-testid="reach-add" />}>
                {t("reach.addPolicy")}
                <CaretRightIcon aria-hidden="true" />
              </MenuTrigger>
              <MenuContent className="w-72">
                <MenuItem onClick={() => void choose("isolate")}>{t("reach.isolate")}</MenuItem>
                <MenuItem onClick={() => void choose("allow-from-ingress-controller")}>
                  {t("reach.allowIngress")}
                </MenuItem>
                {closed.length > 0 ? (
                  <MenuItem onClick={() => setDrawer("pick")}>{t("reach.allowFromPick")}</MenuItem>
                ) : null}
                <LimitOutItem offer={egress.offer} onClick={egress.open} />
              </MenuContent>
            </Menu>
          )
        }
      >
        <Card>
          {summary.open ? (
            <>
              <CardRow label={t("reach.in")} description={t("reach.anyIn")} />
              <CardRow label={t("reach.out")} description={t("reach.anyOut")} />
            </>
          ) : (
            <>
              <Facts className="max-sm:hidden">
                <Fact label={t("reach.policies")}>
                  {rules.map((policy) => (
                    <code key={policy} className="rounded bg-muted px-1">
                      <RuleLink project={project} name={policy} />
                    </code>
                  ))}
                </Fact>
              </Facts>
              <ListRow
                as="div"
                className="sm:hidden"
                title={
                  <Button variant="ghost" className="-ms-3" onClick={() => setDrawer("rules")}>
                    {t("reach.rules", rules.length)}
                    <CaretRightIcon aria-hidden="true" />
                  </Button>
                }
              />
              <Facts>
                <Fact label={t("reach.in")}>
                  <div className="flex min-w-0 flex-1 flex-col gap-1">
                    <p className="text-main">{leadSentence(t, service.name, leadOf(reach))}</p>
                    {summary.groups.map((group) =>
                      summary.few ? (
                        <FewGroup
                          key={group.access}
                          group={group}
                          project={via ? project : undefined}
                        />
                      ) : (
                        <Collapsible
                          key={group.access}
                          open={open === group.access}
                          onOpenChange={() => toggle(group.access)}
                        >
                          <CollapsibleTrigger variant="row">
                            <GroupLabel group={group} />
                          </CollapsibleTrigger>
                          <CollapsibleContent>
                            <GroupTable
                              group={group}
                              project={via ? project : undefined}
                              onAllow={group.access === "allowed" ? undefined : allow}
                            />
                          </CollapsibleContent>
                        </Collapsible>
                      ),
                    )}
                    <span className="flex flex-wrap items-center gap-x-4 gap-y-1.5 py-1">
                      <span className="flex items-center gap-1.5">
                        {t("reach.fromDomains")}
                        <AccessPill access={reach.fromIngressController} />
                      </span>
                      <span className="flex items-center gap-1.5">
                        {t("reach.otherProjects")}
                        <AccessPill access={reach.fromOtherNamespaces} />
                      </span>
                    </span>
                  </div>
                </Fact>
                <Fact label={t("reach.out")}>
                  <span className="flex flex-wrap items-center gap-x-4 gap-y-1.5">
                    <span className="flex items-center gap-1.5">
                      {t("reach.dns")}
                      <AccessPill access={reach.toDns} />
                    </span>
                    <span className="flex items-center gap-1.5">
                      {t("reach.outside")}
                      <AccessPill access={reach.toOutside} />
                    </span>
                    <EgressLimit
                      name={service.name}
                      limit={egress.limit}
                      managed={Boolean(service.provenance.tool)}
                      onEdit={egress.open}
                    />
                  </span>
                </Fact>
              </Facts>
            </>
          )}
        </Card>
      </Section>
      {summary.open ? null : <p className="text-xs text-secondary">{t("reach.cni")}</p>}
      {egress.drawer}
      {problem ? <p className="type-meta text-fail">{problem}</p> : null}
      <ReachDrawer
        drawer={drawer}
        onClose={() => setDrawer(undefined)}
        project={project}
        rules={rules}
        groups={summary.groups}
        closed={closed}
        via={via}
        onAllow={allow}
      />
    </div>
  )
}

/** The drawer a narrow screen opens for the rule list, the peer picker or one access group. */
function ReachDrawer({
  drawer,
  onClose,
  project,
  rules,
  groups,
  closed,
  via,
  onAllow,
}: {
  drawer: "rules" | "pick" | Access | undefined
  onClose: () => void
  project: string
  rules: string[]
  groups: ReturnType<typeof reachSummary>["groups"]
  closed: Peer[]
  via: boolean
  onAllow: (peer: Peer) => void
}) {
  const t = useT()
  const view = reachView(t, drawer, groups)
  const peerProject = via ? project : undefined
  return (
    <Drawer
      open={drawer !== undefined}
      onOpenChange={(next) => (next ? undefined : onClose())}

      closeLabel={t("common.close")}
      title={view?.title}
    >
      {view?.kind === "rules" ? (
        <ul className="flex flex-col divide-y divide-rule">
          {rules.map((policy) => (
            <li key={policy} className="truncate py-2.5">
              <RuleLink project={project} name={policy} />
            </li>
          ))}
        </ul>
      ) : view ? (
        <PeerList
          peers={view.kind === "pick" ? closed : view.peers}
          project={peerProject}
          onAllow={view.kind === "allowed" ? undefined : onAllow}
        />
      ) : null}
    </Drawer>
  )
}

function reachView(
  t: Translate,
  drawer: "rules" | "pick" | Access | undefined,
  groups: ReturnType<typeof reachSummary>["groups"],
) {
  if (drawer === undefined) return undefined
  if (drawer === "rules") return { kind: drawer, title: t("reach.policies"), peers: [] }
  if (drawer === "pick") return { kind: drawer, title: t("reach.allowFromPick"), peers: [] }
  const peers = groups.find((g) => g.access === drawer)?.peers ?? []
  return { kind: drawer, title: `${t(`reach.${drawer}`)} ${peers.length}`, peers }
}

function planTitle(t: Translate, kind: string, service: string, from: string) {
  if (kind === "isolate") return t("reach.planIsolate", service)
  if (kind === "allow-from-ingress-controller") return t("reach.planAllowIngress", service)
  return t("reach.planAllowFrom", from, service)
}

function LimitOutItem({ offer, onClick }: { offer: boolean; onClick: () => void }) {
  const t = useT()
  if (!offer) return null
  return (
    <MenuItem data-testid="limit-out" onClick={onClick}>
      {t("reach.limitOut")}
    </MenuItem>
  )
}

/** Zeabur's egress limit of a service: whether to offer one, and its drawer. */
function useEgressLimit(project: string, service: Service, reach: Schemas.NetworkPolicyService) {
  const [open, setOpen] = useState(false)
  const limit = reach.egressLimit ?? undefined
  return {
    limit,
    offer: !limit && !service.provenance.tool,
    open: () => setOpen(true),
    drawer: open ? (
      <Suspense fallback={null}>
        <EgressLimitDrawer
          project={project}
          service={service}
          was={limit}
          onClose={() => setOpen(false)}
        />
      </Suspense>
    ) : null,
  }
}

/** The addresses Zeabur's egress limit lets the pods reach, with a way to change them. */
function EgressLimit({
  name,
  limit,
  managed,
  onEdit,
}: {
  name: string
  limit?: string[]
  managed: boolean
  onEdit: () => void
}) {
  const t = useT()
  const gate = useHereGate("changeNetworkPolicies")
  if (!limit) return null
  return (
    <span className="flex w-full flex-wrap items-center gap-x-2 gap-y-1">
      <span className="type-meta break-words text-secondary">
        {limit.length > 0 ? t("ip.out.only", t("common.list", limit)) : t("ip.out.none")}
      </span>
      <GateTip gate={gate}>
        <Button
          variant="secondary"
          disabled={managed}
          aria-label={t("ip.editOut", name)}
          onClick={onEdit}
        >
          {t("ip.edit")}
        </Button>
      </GateTip>
    </span>
  )
}

function leadSentence(t: Translate, name: string, lead: Lead): string {
  const peers = lead.allowed + lead.limited + lead.blocked
  const clauses: string[] = []
  if (peers > 0)
    clauses.push(
      lead.allowed === 0
        ? t("reach.lead.none", name)
        : lead.allowed === peers
          ? t("reach.lead.all", name)
          : t("reach.lead.only", name, lead.allowed),
    )
  const by = (access: Access, servicesToo: boolean) => [
    ...(servicesToo && lead[access] > 0 ? [t("reach.services", lead[access])] : []),
    ...(lead.otherProjects === access ? [t("reach.lead.otherProjects")] : []),
    ...(lead.domains === access ? [t("reach.lead.domains")] : []),
  ]
  // "1 service is", every other subject is plural.
  const one = (items: string[], access: Access) =>
    items.length === 1 && lead[access] === 1 && items[0] === t("reach.services", 1)
  const blocked = by("blocked", lead.allowed > 0 || lead.limited > 0)
  const limited = by("limited", true)
  const allowed = by("allowed", false)
  if (blocked.length > 0)
    clauses.push(t("reach.lead.blocked", t("common.list", blocked), one(blocked, "blocked")))
  if (limited.length > 0)
    clauses.push(t("reach.lead.limited", t("common.list", limited), one(limited, "limited")))
  if (allowed.length > 0) clauses.push(t("reach.lead.allowed", t("common.list", allowed), false))
  return t("reach.lead", clauses, peers === 0)
}

/** Few peers: the verdict once, then every name; with `project`, each set of names with the
 * rules that decide it. */
function FewGroup({ group, project }: { group: PeerGroup; project?: string }) {
  const t = useT()
  return (
    <span className="flex flex-wrap items-baseline gap-x-2 gap-y-1 py-1">
      <AccessPill access={group.access} />
      <span className="flex min-w-0 flex-col gap-1">
        {(project ? byRules(group.peers) : [{ via: [], peers: group.peers }]).map((part) => (
          <span key={part.via.join(",")} className="flex flex-wrap items-baseline gap-x-2">
            <span className="min-w-0 font-mono text-xs" translate="no">
              {part.peers.map((p) => p.name).join(", ")}
            </span>
            {project && part.via.length > 0 ? (
              <span className="type-meta text-secondary">
                {t("reach.via")}
                {t("common.colon")}
                <RuleLinks project={project} via={part.via} />
              </span>
            ) : null}
          </span>
        ))}
      </span>
    </span>
  )
}

function GroupLabel({ group }: { group: PeerGroup }) {
  const t = useT()
  const { names, more } = namesShown(group)
  return (
    <>
      <AccessPill access={group.access}>
        <span className="tabular-nums">{group.peers.length}</span>
      </AccessPill>
      <span className="flex min-w-0 flex-1 items-baseline gap-1.5 max-sm:hidden">
        <span className="min-w-0 truncate font-mono text-xs" translate="no">
          {names.join(", ")}
        </span>
        {names.length > 0 && more > 0 ? (
          <span className="shrink-0 type-meta text-secondary">{t("reach.more", more)}</span>
        ) : null}
      </span>
    </>
  )
}

/** A group opened in place: its peers in a bounded, filterable, sortable table; with `project`,
 * the rules that decide them, once when they share them, else in a column. */
function GroupTable({
  group,
  project,
  onAllow,
}: {
  group: PeerGroup
  project?: string
  onAllow?: (peer: Peer) => void
}) {
  const t = useT()
  const gate = useHereGate("changeNetworkPolicies")
  const [query, setQuery] = useState("")
  const [descending, setDescending] = useState(false)
  const peers = filterPeers(group.peers, query)
  const sorted = descending ? peers.toReversed() : peers
  const shared = project ? sharedRules(group.peers) : undefined
  const column = project && !shared ? project : undefined
  return (
    <div className="mb-2 flex flex-col gap-2">
      {project && shared ? <SharedRules project={project} via={shared} /> : null}
      <FilterField value={query} onChange={setQuery} label={t("reach.filter")} />
      <Table scrollClassName="max-h-90" aria-label={t(`reach.${group.access}`)}>
        <TableHeader sticky>
          <TableRow>
            <TableHead>
              <Button
                variant="ghost"
                type="button"
                aria-pressed={descending}
                onClick={() => setDescending((d) => !d)}
              >
                {t("reach.service")}
                <CaretUpDownIcon aria-hidden="true" />
              </Button>
            </TableHead>
            {column ? <TableHead>{t("reach.via")}</TableHead> : null}
            {onAllow ? (
              <TableHead>
                <span className="sr-only">{t("table.actions")}</span>
              </TableHead>
            ) : null}
          </TableRow>
        </TableHeader>
        <TableBody>
          {sorted.map((peer) => (
            <TableRow key={peer.id}>
              <TableCell className="max-w-0" translate="no">
                <span className="block truncate font-mono">{peer.name}</span>
              </TableCell>
              {column ? (
                <TableCell>
                  <RuleLinks project={column} via={peer.via} />
                </TableCell>
              ) : null}
              {onAllow && peer.canAllow ? (
                <TableCell className="w-px text-right">
                  <GateTip gate={gate}>
                    <Button variant="ghost" className="-me-3" onClick={() => onAllow(peer)}>
                      {t("reach.allow")}
                    </Button>
                  </GateTip>
                </TableCell>
              ) : null}
            </TableRow>
          ))}
          {sorted.length === 0 ? (
            <TableRow>
              <TableCell>{t("reach.noMatch")}</TableCell>
            </TableRow>
          ) : null}
        </TableBody>
      </Table>
    </div>
  )
}

/** A drawer's list: a filter, then names, each with Allow when it is not allowed yet; with
 * `project`, the rules that decide them, once when they share them. */
function PeerList({
  peers,
  project,
  onAllow,
}: {
  peers: Peer[]
  project?: string
  onAllow?: (peer: Peer) => void
}) {
  const t = useT()
  const gate = useHereGate("changeNetworkPolicies")
  const [query, setQuery] = useState("")
  const shown = filterPeers(peers, query)
  const shared = project ? sharedRules(peers) : undefined
  const each = project && !shared ? project : undefined
  return (
    <div className="flex flex-col gap-3">
      {project && shared ? <SharedRules project={project} via={shared} /> : null}
      <FilterField value={query} onChange={setQuery} label={t("reach.filter")} wide />
      <ul className="flex flex-col divide-y divide-rule">
        {shown.map((peer) => (
          <ListRow
            key={peer.id}
            title={
              <span className="truncate font-mono text-sm" translate="no">
                {peer.name}
              </span>
            }
            description={
              each && peer.via.length > 0 ? (
                <span className="type-meta text-secondary">
                  {t("reach.via")}
                  {t("common.colon")}
                  <RuleLinks project={each} via={peer.via} />
                </span>
              ) : null
            }
            actions={
              onAllow && peer.canAllow ? (
                <GateTip gate={gate}>
                  <Button variant="secondary" onClick={() => onAllow(peer)}>
                    {t("reach.allow")}
                  </Button>
                </GateTip>
              ) : null
            }
          />
        ))}
        {shown.length === 0 ? (
          <li className="py-2 text-sm text-secondary">{t("reach.noMatch")}</li>
        ) : null}
      </ul>
    </div>
  )
}
