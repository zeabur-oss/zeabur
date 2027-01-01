// Service details on Overview: what runs, what the last deployment changed, where it runs and what
// it works with. A row only for what is known.
import { useQuery } from "@tanstack/react-query"
import { Link } from "@tanstack/react-router"
import type { ReactNode } from "react"

import { shownData, type Schemas } from "@/api/client"
import { projectQuery } from "@/api/queries/projects"
import { releasesQuery } from "@/api/queries/deployments"
import { More } from "@/components/bits"
import { useGate } from "@/components/gate"
import { FactValue, OverviewFact, OverviewFacts, OverviewPart } from "@/components/overview-card"
import { refusedAmong } from "@/components/refused"
import { SignInFacts } from "@/components/sign-in"
import { useI18n, useSentence, useT } from "@/i18n"
import { kindName } from "@/i18n/kind-name"
import { formatAgo, formatMoment, formatTime } from "@/lib/format"
import { objectKey, parseObjectKey } from "@/lib/objects"
import { cn } from "@/lib/utils"
import { branchOf, shortSha } from "@/model/builds"
import type { Edge } from "@/model/connections"
import { madeBy } from "@/model/deployments"
import { ownerChain, ownerName, type Owner } from "@/model/owners"
import { wentBack } from "@/model/recent"
import { changesOf, type Changes, type VariableChange } from "@/model/release-settings"
import {
  imageParts,
  isTask,
  serviceTitle,
  sitesOf,
  statusOf,
  type Network,
  type Service,
} from "@/model/service"
import { templateAmounts } from "@/model/usage"
import { refusedPlaces } from "@/model/refused-places"
import type { ServicePlace } from "@/lib/page-places"
import { useAmountWords } from "@/components/numbers/amounts"
import { useServiceBuilds } from "@/routes/service/builds"
import { ScalingFact } from "@/routes/service/event-scaling"
import { RelatedFacts } from "@/routes/service/related"
import { showsAbove, type Facts } from "@/routes/service/service-numbers"
import { Skeleton } from "@zeabur-oss/design-system/components/skeleton"
import { Tooltip } from "@zeabur-oss/design-system/components/tooltip"

const SHOWN = 3

interface Shown {
  project: string
  service: Service
  services: Service[]
  network: Network
  unreadable: Schemas.Status[]
  edges: Edge[]
  facts: Facts
  onTab: (place: ServicePlace) => void
}

export function ServiceDetails(shown: Shown) {
  const { project, service, services, edges, facts } = shown
  const t = useT()
  const releases = useQuery({
    ...releasesQuery(project, service.kind, service.name),
    enabled: !isTask(service.kind),
  })
  const items = shownData(releases)?.items ?? []
  const current = items.find((release) => release.current) ?? items[0]
  // After going back, the release before it is not the one it replaced.
  const back = wentBack(items) !== undefined
  const before = current && !back ? items[items.indexOf(current) + 1] : undefined
  const changes = before && changesOf(before)
  const task = isTask(service.kind)
  // Memory and CPU stand here when the numbers above have not got them.
  const amounts =
    !task &&
    !showsAbove(facts, "memory") &&
    facts.amounts.state !== "none" &&
    service.pods.length > 0
  return (
    <OverviewPart
      id="details"
      title={t("details.title")}
      // Alone in its row when nothing happened lately.
      className="@3xl:only:col-span-2"
      aside={current?.createdAt && !back ? <DeployedAt iso={current.createdAt} /> : undefined}
    >
      <OverviewFacts>
        <Source project={project} service={service} changes={changes} />
        {changes ? (
          <Variables changes={changes} failing={statusOf(service).health === "fail"} />
        ) : null}
        {amounts ? <AmountFacts service={service} facts={facts} /> : <Servers service={service} />}
        {amounts || task || facts.rule?.queue ? null : <Domain {...shown} />}
        <ScalingFact project={project} service={service} />
        <RelatedFacts project={project} service={service} services={services} edges={edges} />
        <SignInFacts project={project} service={service} />
        {service.provenance.tool ? (
          <OverviewFact label={t("details.managedBy")}>
            <FactValue>
              <span translate="no">{service.provenance.tool}</span>
            </FactValue>
          </OverviewFact>
        ) : null}
        <CreatedBy project={project} service={service} />
        <KubernetesName service={service} />
      </OverviewFacts>
    </OverviewPart>
  )
}

/** Two apps can share a title. */
function KubernetesName({ service }: { service: Service }) {
  const t = useT()
  if (serviceTitle(service) === service.name) return null
  return (
    <OverviewFact label={t("details.kubernetesName")}>
      <FactValue>
        <Code>{service.name}</Code>
      </FactValue>
    </OverviewFact>
  )
}

const HOUR = 3_600_000

function DeployedAt({ iso }: { iso: string }) {
  const { t, locale } = useI18n()
  const recent = Date.now() - Date.parse(iso) < HOUR
  return (
    <Tooltip content={formatTime(iso, locale)}>
      <time dateTime={iso} className="tabular-nums">
        {t("details.deployed", (recent ? formatAgo : formatMoment)(iso, locale))}
      </time>
    </Tooltip>
  )
}

const Code = ({ className, children }: { className?: string; children: ReactNode }) => (
  <span className={cn("min-w-0 type-mono wrap-anywhere", className)} translate="no">
    {children}
  </span>
)

/** What it runs: the commit, the uploaded folder, else the image with the change of its version. */
function Source({
  project,
  service,
  changes,
}: {
  project: string
  service: Service
  changes?: Changes
}) {
  const t = useT()
  const { builds, built } = useServiceBuilds(project, service)
  const [made] = built
  if (!made) return service.image ? <Image image={service.image} change={changes?.image} /> : null
  const { build, image } = made
  // The server matched the Build to this image by its repository.
  const by = madeBy(image, [build], builds.runs, { [image]: build.repository ?? "" }, [build.name])
  return (
    <OverviewFact label={t("icon.code")}>
      <FactValue>
        {build.archive ? (
          t("details.uploaded")
        ) : (
          <Commit commit={shortSha(by?.run?.revision)} branch={branchOf(build)} />
        )}
      </FactValue>
    </OverviewFact>
  )
}

function Commit({ commit, branch }: { commit?: string; branch?: string }) {
  const t = useT()
  return (
    <>
      {commit ? <Code>{commit}</Code> : null}
      <span className={cn("min-w-0 wrap-anywhere", commit && "text-secondary")}>
        {branch ? t("builds.onBranch", branch) : t("builds.defaultBranch")}
      </span>
    </>
  )
}

const said = (...parts: (string | undefined)[]) => parts.filter(Boolean)

function Image({ image, change }: { image: string; change?: Changes["image"] }) {
  const t = useT()
  const { repository, tag, digest } = imageParts(image)
  const now = said(repository.split("/").at(-1), tag ?? digest?.slice(0, 12))
  const moved = change && !change.same
  return (
    <OverviewFact label={t("overview.image")}>
      <Tooltip content={<Code>{image}</Code>}>
        <span className="flex min-h-7 max-w-full min-w-0 flex-wrap items-center gap-x-2 text-sm text-main">
          <Code>
            {moved
              ? `${said(change.name, change.from).join(" ")} → ${change.to}`
              : now.join(change ? ":" : " ")}
          </Code>
          {change?.same ? (
            <span className="text-secondary">{t("details.contentUpdated")}</span>
          ) : null}
        </span>
      </Tooltip>
    </OverviewFact>
  )
}

/** The variables and the other settings the last deployment changed. */
function Variables({ changes, failing }: { changes: Changes; failing: boolean }) {
  const t = useT()
  const write = useSentence()
  const { changed, added, removed, others } = changes
  return (
    <>
      <VariableFact label={t("details.variablesChanged")} of={changed} />
      <VariableFact label={t("details.variablesAdded")} of={added} />
      <VariableFact
        label={t("details.variablesRemoved")}
        of={removed}
        className={failing ? "text-fail-strong" : undefined}
      />
      {others.length > 0 ? (
        <OverviewFact label={t("details.otherChanges")}>
          <FactValue>
            <span className="min-w-0 wrap-anywhere">
              {t("common.list", others.slice(0, SHOWN).map(write))}
              <Rest of={others} />
            </span>
          </FactValue>
        </OverviewFact>
      ) : null}
    </>
  )
}

const Rest = ({ of }: { of: readonly unknown[] }) => {
  const t = useT()
  const rest = of.length - SHOWN
  return rest > 0 ? <span className="ml-2 text-secondary">{t("common.more", rest)}</span> : null
}

function VariableFact({
  label,
  of,
  className,
}: {
  label: string
  of: VariableChange[]
  className?: string
}) {
  if (of.length === 0) return null
  return (
    <OverviewFact label={label}>
      <span className="flex min-h-7 min-w-0 flex-col justify-center gap-0.5 text-sm text-main">
        {of.slice(0, SHOWN).map(({ name, from, to }) => (
          <Code key={name} className={cn("line-clamp-2", className)}>
            {to === undefined ? name : `${name} ${from || '""'} → ${to || '""'}`}
          </Code>
        ))}
        <Rest of={of} />
      </span>
    </OverviewFact>
  )
}

function Servers({ service }: { service: Service }) {
  const t = useT()
  const nodes = [...new Set(service.pods.flatMap((pod) => pod.node ?? []))].toSorted()
  if (nodes.length === 0) return null
  return (
    <OverviewFact label={t("cluster.nodes")}>
      <FactValue>
        <span className="min-w-0 wrap-anywhere">
          <span translate="no">{t("common.list", nodes.slice(0, SHOWN))}</span>
          <Rest of={nodes} />
        </span>
      </FactValue>
    </OverviewFact>
  )
}

/** Where it is reached from outside, or that it is not and how to change that. */
function Domain({ project, service, network, unreadable, onTab }: Shown) {
  const t = useT()
  const gate = useGate(project, "changeDomains")
  if (refusedAmong(unreadable, refusedPlaces.routes).length > 0) return null
  const [first, ...more] = sitesOf(network, service)
  return (
    <OverviewFact label={t("common.domains")}>
      <FactValue>
        <span className="min-w-0 wrap-anywhere" translate={first ? "no" : undefined}>
          {first?.host ?? t("service.noDomain")}
        </span>
        {more.length > 0 ? (
          <More onClick={() => onTab("networking")}>{t("common.more", more.length)}</More>
        ) : null}
        {!first && gate.open ? (
          <More onClick={() => onTab("networking")}>{t("net.addDomain")}</More>
        ) : null}
      </FactValue>
    </OverviewFact>
  )
}

/** Memory and CPU where the numbers above are others. */
function AmountFacts({ service, facts: { amounts } }: { service: Service; facts: Facts }) {
  const t = useT()
  const words = useAmountWords()
  return (["memory", "cpu"] as const).map((metric) => {
    const said =
      amounts.state === "known"
        ? words(metric, amounts, service.pods, templateAmounts(service).limits)
        : undefined
    // A replica that never ran has no amounts.
    if (amounts.sum && amounts.sum[metric] === undefined) return null
    return (
      <OverviewFact key={metric} label={t(`resources.${metric}`)}>
        <FactValue>
          {said ? (
            <span className="flex min-w-0 flex-wrap gap-x-2 tabular-nums">
              <span className={cn(said.tone === "quiet" && "text-tertiary")}>{said.value}</span>
              <span className="text-secondary">{said.note}</span>
            </span>
          ) : (
            <Skeleton className="h-4 w-32" />
          )}
        </FactValue>
      </OverviewFact>
    )
  })
}

/** The objects above it that made it, such as an operator's. */
function CreatedBy({ project, service }: { project: string; service: Service }) {
  const t = useT()
  const owners = useQuery({ ...projectQuery(project), select: (d) => d.owners ?? [] }).data ?? []
  const chain = ownerChain(service, owners)
  if (chain.length === 0) return null
  return (
    <OverviewFact label={t("overview.createdBy")}>
      <FactValue>
        <span className="flex min-w-0 flex-wrap items-baseline gap-x-1.5">
          {chain.map((owner, i) => (
            <span key={owner.id} className="flex min-w-0 items-baseline gap-1.5">
              {i > 0 ? <span aria-hidden="true">←</span> : null}
              <OwnerLink project={project} owner={owner} />
            </span>
          ))}
        </span>
      </FactValue>
    </OverviewFact>
  )
}

/** Opens the owner on the objects page, where its description and YAML are. */
function OwnerLink({ project, owner }: { project: string; owner: Owner }) {
  const t = useT()
  const address = parseObjectKey(owner.id)
  return (
    <Link
      to="/projects/$project/objects"
      params={{ project }}
      search={{ object: address ? objectKey(address) : undefined }}
      className="truncate hover:underline"
      translate="no"
    >
      {kindName(t, owner.kind)} {ownerName(owner)}
    </Link>
  )
}
