// What every form of a new service shares: the way back over its title, the fields beside what they
// make, one button, the YAML behind a link, and the settings most people leave alone.
import { Link } from "@tanstack/react-router"
import { lazy, Suspense, useEffect, useEffectEvent, useRef, useState, type ReactNode } from "react"
import ArrowLeftIcon from "~icons/ph/arrow-left"
import CaretRightIcon from "~icons/ph/caret-right"

import type { Check } from "@/components/add/check"
import {
  DeployLayout,
  FieldCard,
  LinkButton,
  WillBeCreated,
  type Made,
} from "@/components/add/deploy-layout"
import { FormField, TrimmedInput } from "@/components/form-field"
import { LoadingRows } from "@/components/page"
import type { useDeploy } from "@/components/plan/deploy"
import { FormDrawer } from "@/components/plan/plan-drawer"
import type { PlanAsk } from "@/components/plan/planner"
import { Problem } from "@/components/problem"
import { useT, type Translate } from "@/i18n"
import { hostPlaceholder } from "@/model/image-service"
import { Button } from "@zeabur-oss/design-system/components/button"
import {
  Collapsible,
  CollapsibleContent,
  CollapsibleTrigger,
} from "@zeabur-oss/design-system/components/collapsible"
import { PageHeader } from "@zeabur-oss/design-system/components/page-header"
import { Label } from "@zeabur-oss/design-system/components/label"
import { Switch } from "@zeabur-oss/design-system/components/switch"

const PlannedYaml = lazy(() =>
  import("@/components/plan/planned-objects").then((m) => ({ default: m.PlannedYaml })),
)

/** The page's title, under the way back to every other choice. */
export function CreateHead({ project, title }: { project: string; title: string }) {
  const t = useT()
  return (
    <div className="flex flex-col items-start gap-3">
      <Link
        to="/projects/$project/create"
        params={{ project }}
        className="flex items-center gap-1.5 type-body text-secondary hover:text-main"
      >
        <ArrowLeftIcon className="size-4" aria-hidden="true" />
        {t("project.entry.create")}
      </Link>
      <PageHeader title={title} />
    </div>
  )
}

type Deployment = ReturnType<typeof useDeploy>

/** Why the server refused the deploy, brought into view. */
export function Refusal({ problem }: { problem: Deployment["refusal"] }) {
  const shown = useRef<HTMLDivElement>(null)
  useEffect(() => {
    if (problem) shown.current?.scrollIntoView({ block: "center" })
  }, [problem])
  if (!problem) return null
  return (
    <div ref={shown}>
      <Problem problem={problem} />
    </div>
  )
}

/** What a form reads before it goes on. */
export interface Read {
  /** It is still being read; Deploy waits for it. */
  pending: boolean
  /** What the person typed and chose, without what the read fills in: a change of it drops the
   * waiting click. */
  typed: readonly unknown[]
}

const NOTHING_READ: Read = { pending: false, typed: [] }

/** `ask` is what the fields ask for; it is read only once `check` lets the form go on. */
export function CreateForm({
  project,
  check,
  ask,
  deployment,
  read = NOTHING_READ,
  blocked = false,
  action,
  made,
  notes,
  links,
  below,
  children,
}: {
  project: string
  check: Check
  ask: () => PlanAsk
  deployment: Deployment
  read?: Read
  blocked?: boolean
  action: string
  made: readonly Made[]
  /** What to know before it is made, under the list. */
  notes?: readonly string[]
  /** Beside "View YAML". */
  links?: ReactNode
  /** Under the card of fields. */
  below?: ReactNode
  children: ReactNode
}) {
  const t = useT()
  const [viewed, setViewed] = useState<PlanAsk>()
  const { run: deploy, waiting } = useAfterRead(read, () => {
    if (check.check()) void deployment.deploy(ask())
  })
  return (
    <form
      ref={check.form}
      noValidate
      onSubmit={(event) => {
        // React passes a submit in a drawer on to the form that renders it.
        if (event.target !== event.currentTarget) return
        event.preventDefault()
        deploy()
      }}
    >
      <DeployLayout
        aside={
          <>
            <WillBeCreated items={made} notes={notes} />
            <Button type="submit" loading={deployment.deploying || waiting} disabled={blocked}>
              {action}
            </Button>
            <div className="flex flex-wrap items-center gap-x-4 gap-y-2">
              <LinkButton
                onClick={() => {
                  if (check.check()) setViewed(ask())
                }}
              >
                {t("deploy.yaml")}
              </LinkButton>
              {links}
            </div>
          </>
        }
      >
        <Refusal problem={deployment.refusal} />
        <FieldCard>{children}</FieldCard>
        {below}
      </DeployLayout>
      {viewed ? (
        <FormDrawer
          title={t("deploy.yamlTitle")}
          footer={undefined}
          onClose={() => setViewed(undefined)}
        >
          <Suspense fallback={<LoadingRows label={t("common.loading")} rows={4} />}>
            <PlannedYaml project={project} changes={viewed.changes} />
          </Suspense>
        </FormDrawer>
      ) : null}
      {deployment.dialog}
    </form>
  )
}

/** "More settings", open while one of its fields is `refused`. */
export function FoldedFields({ refused, children }: { refused: boolean; children: ReactNode }) {
  const t = useT()
  const [open, setOpen] = useState(false)
  return (
    <Collapsible open={open || refused} onOpenChange={setOpen}>
      <CollapsibleTrigger variant="disclosure">
        <CaretRightIcon aria-hidden="true" />
        {t("add.more")}
      </CollapsibleTrigger>
      <CollapsibleContent>
        <div className="flex flex-col gap-5 pt-4">{children}</div>
      </CollapsibleContent>
    </Collapsible>
  )
}

interface Domains {
  suffixes?: string[]
  clusterIssuer?: string | null
}

/** Whether the service is on the internet and, when it is, at which domain. */
export function PublicFields({
  project,
  canPublish,
  on,
  onToggle,
  host,
  onHost,
  domains,
  error,
}: {
  project: string
  canPublish: boolean
  on: boolean
  onToggle: (on: boolean) => void
  host: string
  onHost: (host: string) => void
  domains: Domains
  error: string[]
}) {
  const t = useT()
  if (!canPublish) return <p className="type-meta text-muted-foreground">{t("add.noPublicUrl")}</p>
  const ready = domains.suffixes?.some((suffix) => host.endsWith(`.${suffix}`))
  return (
    <div className="flex flex-col gap-3">
      <div className="flex items-center justify-between gap-3">
        <Label htmlFor="deploy-public">{t("deploy.public")}</Label>
        <Switch id="deploy-public" checked={on} onCheckedChange={onToggle} />
      </div>
      {on ? (
        <FormField
          label={t("deploy.domain")}
          hint={
            <>
              <span className="block">{t(ready ? "deploy.domainReady" : "deploy.domainOwn")}</span>
              {domains.clusterIssuer ? null : <span className="block">{t("add.httpOnly")}</span>}
            </>
          }
          errors={error}
        >
          <TrimmedInput
            size="sm"
            mono
            inputMode="url"
            value={host}
            placeholder={hostPlaceholder(project, domains.suffixes?.[0])}
            autoComplete="off"
            spellCheck={false}
            onValue={onHost}
          />
        </FormField>
      ) : null}
    </div>
  )
}

/** The domain a service gets, for the list of what will be made. */
export const madeDomain = (t: Translate, host: string, domains: Domains): Made[] =>
  host
    ? [
        {
          name: host,
          detail: t(domains.clusterIssuer ? "deploy.domainHttps" : "deploy.domainHttp"),
        },
      ]
    : []

/** `run`, and again once the read ends when it was asked for meanwhile: a click before an answer
 * the form depends on is kept, not dropped. An edit by the person drops it. */
export function useAfterRead({ pending, typed }: Read, run: () => void) {
  // What was typed at the click that waits.
  const [clicked, setClicked] = useState<readonly unknown[]>()
  const edited = clicked?.some((value, i) => !Object.is(value, typed[i])) ?? false
  if (edited) setClicked(undefined)
  const waiting = clicked !== undefined && !edited
  const rerun = useEffectEvent(run)
  useEffect(() => {
    if (!waiting || pending) return
    setClicked(undefined)
    rerun()
  }, [waiting, pending])
  return {
    waiting,
    run: () => {
      if (pending) setClicked(typed)
      run()
    },
  }
}
