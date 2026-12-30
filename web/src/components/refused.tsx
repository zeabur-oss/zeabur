import type { ReactNode } from "react"
import CaretRightIcon from "~icons/ph/caret-right"
import LockSimpleIcon from "~icons/ph/lock-simple"
import WarningCircleIcon from "~icons/ph/warning-circle"

import type { Problem, Schemas } from "@/api/client"
import {
  Collapsible,
  CollapsibleContent,
  CollapsibleTrigger,
} from "@zeabur-oss/design-system/components/collapsible"
import { EmptyPage } from "@/components/empty-page"
import { useT, type Translate } from "@/i18n"
import { fixes } from "@/i18n/en-fixes"
import { invalidText, isRefused, resourceOf, unusable } from "@/lib/status"
import { cn } from "@/lib/utils"
import { engineName } from "@/model/databases"
import { isRefusal } from "@/model/problem"

/** `hint`: a permission hint said no before anything reached the cluster. */
export type Refusal = Problem | "unreadable" | "hint"

export { isRefusal }

export function permission(verb: string, resource: string, group = ""): string {
  return `${verb} ${group ? `${resource}.${group}` : resource}`
}

/** The catalogue's `fix` is what the line already says; only one written for the occasion is added. */
function serverSentences(problem?: Problem): string[] {
  if (!problem) return []
  const fix =
    problem.kind === "forbidden" && problem.fix !== fixes["problem.fix.forbidden"]
      ? [problem.fix]
      : []
  return [problem.detail, ...fix].filter(Boolean)
}

export function Refused({
  refusal,
  what,
  missing,
  line,
  children,
}: {
  refusal: Refusal
  what?: string
  missing?: string[]
  line?: boolean
  children?: ReactNode
}) {
  const t = useT()
  const sentence = what ? t("refused.rightsFor", what) : t("refused.rights")
  const details = detailsOf(refusal, missing, children)
  return (
    <div
      data-refused=""
      className={cn("text-sm", !line && "rounded-lg border border-dashed px-4 py-3")}
    >
      <Collapsible>
        <div className="flex flex-wrap items-center gap-x-3 gap-y-1.5">
          <p className="flex min-w-0 items-start gap-2 text-muted-foreground">
            <LockSimpleIcon aria-hidden="true" className="mt-0.5 size-4 shrink-0" />
            <span>
              {sentence} {t("refused.ask")}
            </span>
          </p>
          {details ? <DetailsTrigger /> : null}
        </div>
        {details ? (
          <CollapsibleContent>
            <Details {...details} />
          </CollapsibleContent>
        ) : null}
      </Collapsible>
    </div>
  )
}

/** In place of a whole page or tab the person may not read. */
export function RefusedPage({
  refusal,
  what,
  missing,
  children,
}: {
  refusal: Refusal
  what: string
  missing?: string[]
  children?: ReactNode
}) {
  const t = useT()
  const details = detailsOf(refusal, missing, children)
  return (
    <div data-refused="">
      <EmptyPage icon={LockSimpleIcon} title={t("refused.page", what)} text={t("refused.ask")}>
        {details ? (
          <DetailsDisclosure className="flex w-full max-w-content flex-col items-center">
            <Details {...details} />
          </DetailsDisclosure>
        ) : null}
      </EmptyPage>
    </div>
  )
}

export function DetailsDisclosure({
  label,
  children,
  className,
}: {
  label?: string
  children: ReactNode
  className?: string
}) {
  return (
    <Collapsible className={className}>
      <DetailsTrigger>{label}</DetailsTrigger>
      <CollapsibleContent>{children}</CollapsibleContent>
    </Collapsible>
  )
}

interface RefusalDetails {
  rules: string[]
  sentences: string[]
  status?: Schemas.Status
  children?: ReactNode
}

function deniedRules(problem?: Problem): string[] {
  const denied = problem?.denied
  return denied ? [permission(denied.verb, denied.resource, denied.group)] : []
}

function detailsOf(
  refusal: Refusal,
  missing: string[] | undefined,
  children: ReactNode,
): RefusalDetails | undefined {
  const problem = typeof refusal === "string" ? undefined : refusal
  const rules = missing ?? deniedRules(problem)
  const sentences = serverSentences(problem)
  const status = problem?.kubernetes ?? undefined
  return rules.length > 0 || sentences.length > 0 || status || children
    ? { rules, sentences, status, children }
    : undefined
}

function DetailsTrigger({ children }: { children?: ReactNode }) {
  const t = useT()
  return (
    <CollapsibleTrigger variant="disclosure">
      <CaretRightIcon aria-hidden="true" />
      {children ?? t("refused.details")}
    </CollapsibleTrigger>
  )
}

function Details({ rules, sentences, status, children }: RefusalDetails) {
  const t = useT()
  return (
    <div className="flex flex-col gap-3 pt-3 text-left">
      <dl className="grid grid-cols-pairs gap-x-4 gap-y-1 font-mono text-xs">
        {rules.length > 0 ? (
          <>
            <dt className="text-muted-foreground">{t("refused.missing")}</dt>
            <dd className="wrap-anywhere" translate="no">
              {rules.join(", ")}
            </dd>
          </>
        ) : null}
        {sentences.length > 0 ? (
          <>
            <dt className="text-muted-foreground">{t("problem.detail")}</dt>
            <dd className="break-words" lang="en">
              {sentences.join(" ")}
            </dd>
          </>
        ) : null}
        {status ? (
          <>
            <dt className="text-muted-foreground">{t("problem.code")}</dt>
            <dd>{status.code}</dd>
            <dt className="text-muted-foreground">{t("problem.reason")}</dt>
            <dd>{status.reason}</dd>
            <dt className="text-muted-foreground">{t("problem.message")}</dt>
            <dd className="break-words">{status.message}</dd>
          </>
        ) : null}
      </dl>
      {children}
    </div>
  )
}

const resourceNames = new Map(
  Object.entries({
    secrets: "refused.secrets",
    configmaps: "refused.config",
    persistentvolumeclaims: "refused.disks",
    services: "refused.addresses",
    nodes: "refused.servers",
    serviceaccounts: "apiTokens.title",
    "ingresses.networking.k8s.io": "refused.domains",
    "httproutes.gateway.networking.k8s.io": "refused.domains",
    "networkpolicies.networking.k8s.io": "refused.connections",
    "deployments.apps": "refused.services",
    "statefulsets.apps": "refused.services",
    "daemonsets.apps": "refused.services",
    "jobs.batch": "refused.jobs",
    "cronjobs.batch": "refused.scheduled",
    pods: "refused.replicas",
    "poddisruptionbudgets.policy": "refused.availability",
    persistentvolumes: "refused.disks",
    namespaces: "refused.membership",
    "storageclasses.storage.k8s.io": "refused.classes",
    "scaledjobs.keda.sh": "refused.jobs",
    "events.events.k8s.io": "refused.events",
    "policyreports.wgpolicyk8s.io": "refused.checks",
    "vulnerabilityreports.aquasecurity.github.io": "refused.checks",
    "exposedsecretreports.aquasecurity.github.io": "refused.checks",
    "backups.k8up.io": "refused.backups",
    "backups.velero.io": "refused.backups",
    "snapshots.k8up.io": "refused.backups",
    "schedules.k8up.io": "refused.schedules",
    "restores.k8up.io": "refused.restores",
    "schedules.velero.io": "refused.schedules",
    "restores.velero.io": "refused.restores",
    "backupstoragelocations.velero.io": "s3d.what",
    "buckets.seaweed.seaweedfs.com": "refused.buckets",
    "clusters.postgresql.cnpg.io": "projectSettings.unreadDatabases",
    "innodbclusters.mysql.oracle.com": "projectSettings.unreadDatabases",
    "mariadbs.k8s.mariadb.com": "projectSettings.unreadDatabases",
    "mongodbcommunity.mongodbcommunity.mongodb.com": "projectSettings.unreadDatabases",
    "perconaservermongodbs.psmdb.percona.com": "projectSettings.unreadDatabases",
    "dragonflies.dragonflydb.io": "projectSettings.unreadDatabases",
    "seaweeds.seaweed.seaweedfs.com": "projectSettings.unreadStores",
    "invitations.identity.zeabur.com": "refused.setupLinks",
    "helmcharts.helm.cattle.io": "refused.componentSettings",
    "helmchartconfigs.helm.cattle.io": "refused.componentSettings",
  } as const),
)

const buildRead = (e: Schemas.Status) =>
  e.details?.group === "builder.zeabur.com" &&
  ["builds", "buildruns"].includes(e.details.kind ?? "")
export const incompleteBuilds = (errors: readonly Schemas.Status[]) => errors.some(buildRead)
export function buildReadHint(t: Translate, errors: readonly Schemas.Status[]) {
  const denied = errors.filter(buildRead).filter(isRefused).map(resourceOf)
  return denied.length
    ? t("builds.denied", t("common.list", [...new Set(denied)]))
    : t("builds.incomplete")
}

export function BuildWarning({ errors }: { errors: readonly Schemas.Status[] }) {
  const t = useT()
  if (!incompleteBuilds(errors)) return null
  return (
    <p role="status" className="type-body text-secondary">
      {buildReadHint(t, errors)}
    </p>
  )
}

const refusals = (errors: readonly Schemas.Status[]) => errors.filter(isRefused)

/** The rights the refused requests need, as kube-apiserver was asked for them. */
export const missingRights = (errors: readonly Schemas.Status[]): string[] =>
  errors.flatMap(({ denied }) =>
    denied ? [permission(denied.verb, denied.resource, denied.group)] : [],
  )

export function refusedAmong(
  errors: readonly Schemas.Status[],
  resources: readonly string[],
): Schemas.Status[] {
  return refusals(errors).filter((e) => resources.includes(resourceOf(e)))
}

export function refusedElsewhere(
  errors: readonly Schemas.Status[],
  placed: readonly string[],
): Schemas.Status[] {
  return refusals(errors).filter((e) => !placed.includes(resourceOf(e)))
}

export const resourceName = (t: Translate, error: Schemas.Status) =>
  t(resourceNames.get(resourceOf(error)) ?? "refused.other")

export function RefusedKinds({
  errors,
  what,
  line,
}: {
  errors: readonly Schemas.Status[]
  what?: string
  line?: boolean
}) {
  const t = useT()
  const refused = refusals(errors)
  if (refused.length === 0) return null
  const names = new Set(refused.map((e) => resourceName(t, e)))
  return (
    <Refused
      refusal="unreadable"
      what={t("refused.see", what ?? t("common.list", [...names]))}
      missing={missingRights(refused)}
      line={line}
    >
      <KubernetesAnswers errors={refused} />
    </Refused>
  )
}

/** In the place of a list that was not read: why. */
export function UnreadList({ error, what }: { error: Schemas.Status; what?: string }) {
  return isRefused(error) ? (
    <RefusedKinds errors={[error]} what={what} line />
  ) : (
    <Unusable errors={[error]} />
  )
}

/** What could not be read, whatever the reason. */
export function UnreadKinds({ errors }: { errors: readonly Schemas.Status[] }) {
  return (
    <>
      <RefusedKinds errors={errors} line />
      <Unusable errors={errors} />
    </>
  )
}

export function RefusedSome({ errors }: { errors: readonly Schemas.Status[] }) {
  const t = useT()
  const refused = refusals(errors)
  if (refused.length === 0) return null
  return (
    <Refused refusal="unreadable" what={t("refused.some")} missing={missingRights(refused)} line>
      <KubernetesAnswers errors={refused} />
    </Refused>
  )
}

function KubernetesAnswers({ errors }: { errors: readonly Schemas.Status[] }) {
  return (
    <ul className="flex flex-col gap-1 font-mono text-xs text-muted-foreground">
      {errors.map((e) => (
        <li key={resourceOf(e)} className="break-words">
          {!e.denied && resourceOf(e) ? resourceOf(e) + " " : null}
          {e.code} {e.reason}: {e.message}
        </li>
      ))}
    </ul>
  )
}

/** One line for what may be missing, with the raw reasons behind Details. */
function Missing({ text, line, children }: { text: string; line?: boolean; children: ReactNode }) {
  return (
    <div className={cn("text-sm", !line && "rounded-lg border border-dashed px-4 py-3")}>
      <Collapsible>
        <div className="flex flex-wrap items-center gap-x-3 gap-y-1.5">
          <p className="flex min-w-0 items-start gap-2 text-muted-foreground">
            <WarningCircleIcon aria-hidden="true" className="mt-0.5 size-4 shrink-0" />
            <span>{text}</span>
          </p>
          <DetailsTrigger />
        </div>
        <CollapsibleContent>
          <div className="pt-3">{children}</div>
        </CollapsibleContent>
      </Collapsible>
    </div>
  )
}

/** The databases that may be missing while their `operators` do not answer. The page reads them
 * again on its own. */
export function UnansweredDatabases({
  operators,
  line,
}: {
  operators: readonly Schemas.DatabaseOperator[]
  line?: boolean
}) {
  const t = useT()
  if (operators.length === 0) return null
  const engines = [...new Set(operators.map((o) => engineName(o.engine)))]
  const names = [...new Set(operators.flatMap((o) => o.component?.name ?? []))]
  return (
    <Missing text={t("refused.unanswered", engines, names)} line={line}>
      <KubernetesAnswers errors={operators.flatMap((o) => o.error ?? [])} />
    </Missing>
  )
}

/** Objects or fields that do not match their definition, or did not read for another reason. */
export function Unusable({ errors }: { errors: readonly Schemas.Status[] | undefined }) {
  const t = useT()
  const failed = unusable(errors)
  if (failed.length === 0) return null
  return (
    <div data-unusable="">
      <Missing text={t("unusable.line")} line>
        <ul className="flex flex-col gap-1 font-mono text-xs text-muted-foreground">
          {failed.map((e) => (
            <li key={invalidText(e)} className="break-words" lang="en">
              {invalidText(e)}
            </li>
          ))}
        </ul>
      </Missing>
    </div>
  )
}
