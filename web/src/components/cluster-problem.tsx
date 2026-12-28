import { Link } from "@tanstack/react-router"
import type { ReactNode } from "react"
import CaretRightIcon from "~icons/ph/caret-right"

import type { Schemas } from "@/api/client"
import { Ago } from "@/components/bits"
import { DocsLink } from "@/components/docs-link"
import { fixLead } from "@/components/origin"
import { Entry } from "@/components/section"
import { StatusDot } from "@/components/status"
import { useSentence, useT } from "@/i18n"
import { serviceLink } from "@/lib/place"
import { useQuantityFormat } from "@/lib/quantity"
import { buttonVariants } from "@zeabur-oss/design-system/components/button"
import {
  Collapsible,
  CollapsibleContent,
  CollapsibleTrigger,
} from "@zeabur-oss/design-system/components/collapsible"

type ListedProblem = Schemas.ListedProblem

/** Up to this many services are named in the row; more go behind a disclosure. */
const NAMED = 3

type On = "home" | "project" | "cluster" | "server"

/** One cause in the cluster, once: what follows from it, what to do, and what it reaches. A
 * project's page leaves out the project's name, and the cluster's pages who can act: their reader
 * can. A server's page names no server. */
export function ClusterProblem({ problem, on }: { problem: ListedProblem; on: On }) {
  const t = useT()
  const write = useSentence()
  const { percent } = useQuantityFormat()
  const { diagnosis, since, nodes = [], also = [] } = problem
  const lead = on === "cluster" || on === "server" ? undefined : fixLead(t, diagnosis.fault.fixer)
  const fix = `${lead ?? ""}${write(diagnosis.fix) ?? ""}`
  return (
    <Entry
      health={diagnosis.severity}
      title={write(diagnosis.cause)}
      action={
        <span className="flex flex-wrap items-center gap-3 type-meta text-secondary">
          {since ? <Ago iso={since} /> : null}
          <Place problem={problem} on={on} />
        </span>
      }
    >
      <p className="text-pretty text-secondary">
        {/* What follows from it shows in the services it reaches, when there are any. */}
        {problem.services.length === 0 ? t("common.sentences", [write(diagnosis.why), fix]) : fix}
      </p>
      {also.length > 0 ? (
        <p className="text-pretty text-secondary">{t("node.also", also.map(write))}</p>
      ) : null}
      {nodes.length > 1 && on !== "server" ? (
        <Members
          label={t("cluster.showMembers", nodes.length)}
          items={nodes.map((node) => ({
            key: node.name,
            node: <span translate="no">{node.name}</span>,
            note:
              node.percent != null ? (
                percent(node.percent / 100)
              ) : node.since ? (
                <Ago iso={node.since} />
              ) : null,
          }))}
        />
      ) : null}
      <Reach problem={problem} showProject={on !== "project"} />
    </Entry>
  )
}

/** Freeing a disk takes steps on the node, which the docs have. */
const DISK = new Set<Schemas.DiagnosisKind>(["nodeDiskFull", "nodeDiskPressure"])

/** Where it is fixed. Home has one button for each problem, so the docs are a step further. */
function Place({
  problem: { diagnosis, nodes = [], also = [] },
  on,
}: {
  problem: ListedProblem
  on: On
}) {
  const t = useT()
  const names = nodes.map((node) => node.name)
  const disks = on === "cluster" && DISK.has(diagnosis.kind)
  // What else is wrong with the server is on its own page.
  const servers = on !== "server" && !(disks && also.length === 0)
  if (diagnosis.remedy === "seeComponents")
    return (
      <Link to="/cluster/components" className={buttonVariants({ variant: "outline", size: "sm" })}>
        {t("settings.components")}
      </Link>
    )
  return (
    <>
      {on !== "home" && DISK.has(diagnosis.kind) ? (
        <span className="flex">
          <DocsLink page="cluster/nodes" anchor={t("node.diskDocsAnchor")}>
            {t("node.diskDocs")}
          </DocsLink>
        </span>
      ) : null}
      {disks ? <DisksLink names={names} /> : null}
      {servers ? <ServersLink names={names} /> : null}
    </>
  )
}

/** Opens the disks, those on the one server when it is one. */
function DisksLink({ names }: { names: readonly string[] }) {
  const t = useT()
  const [name] = names
  const server = names.length === 1 ? name : undefined
  return (
    <Link
      to="/cluster/disks"
      search={{ server }}
      className={buttonVariants({ variant: "outline", size: "sm" })}
    >
      {server === undefined ? t("data.disks") : t("disk.cluster.view", server)}
    </Link>
  )
}

/** Opens the one server, or the list of them when there are several. */
export function ServersLink({ names }: { names: readonly string[] }) {
  const t = useT()
  const [name] = names
  const className = buttonVariants({ variant: "outline", size: "sm" })
  return name !== undefined && names.length === 1 ? (
    <Link to="/cluster/servers/$server" params={{ server: name }} className={className}>
      {t("node.view", name)}
    </Link>
  ) : (
    <Link to="/cluster" hash="cluster-nodes" className={className}>
      {t("cluster.nodes")}
    </Link>
  )
}

/** The services and domains a problem reaches: a few by name, more behind a disclosure. */
export function Reach({
  problem: { services, domains = [] },
  showProject,
}: {
  problem: ListedProblem
  showProject: boolean
}) {
  const t = useT()
  if (services.length === 0) return null
  const reached = domains.length > 0 ? t("problems.domains", domains.length) : undefined
  const link = (s: Schemas.AffectedService) => (
    <Link {...serviceLink(s.project, s)} className="text-foreground hover:underline" translate="no">
      {showProject ? `${s.project}/${s.name}` : s.name}
    </Link>
  )
  if (services.length > NAMED) {
    const label = showProject
      ? t("problems.servicesIn", services.length, new Set(services.map((s) => s.project)).size)
      : t("problems.services", services.length)
    return (
      <Members
        label={reached ? `${label}${t("common.sep")}${reached}` : label}
        items={services.map((s) => ({ key: s.id, node: link(s) }))}
      />
    )
  }
  return (
    <span className="type-meta text-muted-foreground">
      {t("home.affects")}
      {t("common.colon")}
      {services.map((s, i) => (
        <span key={s.id}>
          {i > 0 ? t("common.dot") : null}
          {link(s)}
        </span>
      ))}
      {reached ? `${t("common.sep")}${reached}` : null}
    </span>
  )
}

function Members({
  label,
  items,
}: {
  label: string
  items: { key: string; node: ReactNode; note?: ReactNode }[]
}) {
  return (
    <Collapsible>
      <CollapsibleTrigger variant="disclosure">
        <CaretRightIcon aria-hidden="true" />
        {label}
      </CollapsibleTrigger>
      <CollapsibleContent>
        <ul className="mt-1 flex max-h-60 flex-col overflow-y-auto type-meta">
          {items.map((item) => (
            <li key={item.key} className="flex min-w-0 items-baseline gap-2 py-0.5">
              <span className="min-w-0 truncate">{item.node}</span>
              {item.note ? (
                <span className="shrink-0 text-muted-foreground">{item.note}</span>
              ) : null}
            </li>
          ))}
        </ul>
      </CollapsibleContent>
    </Collapsible>
  )
}

/** Said where a list may miss a problem, so a quiet page is not read as a healthy one. */
export function ProblemsUnchecked({ sources }: { sources: string[] }) {
  const t = useT()
  return (
    <p className="flex items-center gap-2 type-meta text-secondary">
      <StatusDot health="idle" />
      {t("problems.unchecked", t("common.list", sources))}
    </p>
  )
}
