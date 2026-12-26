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
import { useT } from "@/i18n"
import { fixes } from "@/i18n/en-fixes"
import { invalidText, isRefused, resourceOf, unusable } from "@/lib/status"
import { cn } from "@/lib/utils"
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
        {details ? <Details {...details} /> : null}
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
          <Collapsible className="flex w-full max-w-content flex-col items-center">
            <DetailsTrigger />
            <Details {...details} />
          </Collapsible>
        ) : null}
      </EmptyPage>
    </div>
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

function DetailsTrigger() {
  const t = useT()
  return (
    <CollapsibleTrigger variant="disclosure">
      <CaretRightIcon aria-hidden="true" />
      {t("refused.details")}
    </CollapsibleTrigger>
  )
}

function Details({ rules, sentences, status, children }: RefusalDetails) {
  const t = useT()
  return (
    <CollapsibleContent>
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
    </CollapsibleContent>
  )
}

const resourceNames: Record<string, string> = {
  secrets: "Secrets",
  configmaps: "ConfigMaps",
  persistentvolumeclaims: "PersistentVolumeClaims",
  services: "Services",
  nodes: "Nodes",
  "ingresses.networking.k8s.io": "Ingresses",
  "httproutes.gateway.networking.k8s.io": "HTTPRoutes",
  "networkpolicies.networking.k8s.io": "NetworkPolicies",
  "deployments.apps": "Deployments",
  "statefulsets.apps": "StatefulSets",
  "daemonsets.apps": "DaemonSets",
  "jobs.batch": "Jobs",
  "cronjobs.batch": "CronJobs",
  pods: "Pods",
  "poddisruptionbudgets.policy": "PodDisruptionBudgets",
  persistentvolumes: "PersistentVolumes",
  namespaces: "Namespaces",
  "storageclasses.storage.k8s.io": "StorageClasses",
  "scaledjobs.keda.sh": "ScaledJobs",
  "events.events.k8s.io": "Events",
  "policyreports.wgpolicyk8s.io": "PolicyReports",
  "vulnerabilityreports.aquasecurity.github.io": "VulnerabilityReports",
  "exposedsecretreports.aquasecurity.github.io": "ExposedSecretReports",
}

export function incompleteBuilds(errors: readonly Schemas.Status[]): boolean {
  return errors.some(
    (e) =>
      e.details?.group === "builder.zeabur.com" &&
      ["builds", "buildruns"].includes(e.details.kind ?? ""),
  )
}

export function BuildWarning({ errors }: { errors: readonly Schemas.Status[] }) {
  const t = useT()
  if (!incompleteBuilds(errors)) return null
  return (
    <p role="status" className="type-body text-secondary">
      {t("builds.incomplete")}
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

export const resourceName = (error: Schemas.Status) =>
  resourceNames[resourceOf(error)] ?? resourceOf(error)

export function RefusedKinds({
  errors,
  line,
}: {
  errors: readonly Schemas.Status[]
  line?: boolean
}) {
  const t = useT()
  const refused = refusals(errors)
  if (refused.length === 0) return null
  const names = refused.map(resourceName)
  return (
    <Refused
      refusal="unreadable"
      what={t("refused.see", t("common.list", names))}
      missing={missingRights(refused)}
      line={line}
    >
      <KubernetesAnswers errors={refused} />
    </Refused>
  )
}

/** In the place of a list that was not read: why. */
export function UnreadList({ error }: { error: Schemas.Status }) {
  return isRefused(error) ? <RefusedKinds errors={[error]} line /> : <Unusable errors={[error]} />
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
          {e.code} {e.reason}: {e.message}
        </li>
      ))}
    </ul>
  )
}

/** Objects or fields that do not match their definition, or did not read for another reason. */
export function Unusable({ errors }: { errors: readonly Schemas.Status[] | undefined }) {
  const t = useT()
  const failed = unusable(errors)
  if (failed.length === 0) return null
  return (
    <div data-unusable="" className="text-sm">
      <Collapsible>
        <div className="flex flex-wrap items-center gap-x-3 gap-y-1.5">
          <p className="flex min-w-0 items-start gap-2 text-muted-foreground">
            <WarningCircleIcon aria-hidden="true" className="mt-0.5 size-4 shrink-0" />
            <span>{t("unusable.line")}</span>
          </p>
          <CollapsibleTrigger variant="disclosure">
            <CaretRightIcon aria-hidden="true" />
            {t("refused.details")}
          </CollapsibleTrigger>
        </div>
        <CollapsibleContent>
          <ul className="flex flex-col gap-1 pt-3 font-mono text-xs text-muted-foreground">
            {failed.map((e) => (
              <li key={invalidText(e)} className="break-words" lang="en">
                {invalidText(e)}
              </li>
            ))}
          </ul>
        </CollapsibleContent>
      </Collapsible>
    </div>
  )
}
