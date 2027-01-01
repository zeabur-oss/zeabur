// Cluster → Settings → GitHub: the App Zeabur Builder builds private GitHub repositories with, made through
// GitHub's manifest flow, and which projects may use each installation.
import { useMutation, useQuery } from "@tanstack/react-query"
import { getRouteApi, Link, useNavigate } from "@tanstack/react-router"
import { useId, useState } from "react"
import ArrowSquareOutIcon from "~icons/ph/arrow-square-out"
import CaretRightIcon from "~icons/ph/caret-right"
import GithubLogoIcon from "~icons/ph/github-logo"
import WarningIcon from "~icons/ph/warning"

import { isUnread, ApiError, type Schemas } from "@/api/client"
import {
  conversionPlanQuery,
  gitHubAppQuery,
  grantPlanQuery,
  manifestFormQuery,
  startManifest,
} from "@/api/github-app"
import { clusterQuery } from "@/api/queries/cluster"
import { projectsQuery } from "@/api/queries/projects"
import { FormField } from "@/components/form-field"
import { GitHubAppPlanDialog } from "@/components/github-app-plan"
import { FormDrawer, ReviewFooter, ReviewForm } from "@/components/plan/plan-drawer"
import { Problem } from "@/components/problem"
import { SettingsGroup } from "@/components/setting-rows"
import { useT, type Translate } from "@/i18n"
import { useOpenAdd } from "@/components/add/open-add"
import {
  CALLBACK_PATH,
  appName,
  grantChoices,
  nameProblem,
  projectsIn,
  webhookProblem,
} from "@/model/github-app"
import { ClusterFrame } from "@/routes/cluster/frame"
import { Section } from "@/routes/cluster/section"
import { Anchor, SettingLine, useUnread } from "@/routes/cluster/setting-row"
import { Alert, AlertDescription } from "@zeabur-oss/design-system/components/alert"
import { Button, buttonVariants } from "@zeabur-oss/design-system/components/button"
import { Card } from "@zeabur-oss/design-system/components/card"
import { Checkbox } from "@zeabur-oss/design-system/components/checkbox"
import {
  Collapsible,
  CollapsibleContent,
  CollapsibleTrigger,
} from "@zeabur-oss/design-system/components/collapsible"
import { Input } from "@zeabur-oss/design-system/components/input"
import { RadioGroup, RadioOption } from "@zeabur-oss/design-system/components/radio"
import { resourceOf } from "@/lib/status"

type Installation = Schemas.GitHubInstallation
type Grant = { installation: Installation; namespaces: string[] }

const formBox = "flex flex-col gap-4 rounded-xl border border-main bg-card p-5"

function External({
  href,
  size = "sm",
  children,
}: {
  href: string
  size?: "xs" | "sm"
  children: string
}) {
  return (
    <a
      href={href}
      target="_blank"
      rel="noreferrer"
      className={buttonVariants({ size, variant: size === "xs" ? "ghost" : "outline" })}
    >
      {children}
      <ArrowSquareOutIcon aria-hidden="true" data-icon="inline-end" />
    </a>
  )
}

/** `asked` when a project's form led here to connect GitHub. */
function DeployFromGitHub({ project, asked }: { project?: string; asked: boolean }) {
  const t = useT()
  // Back from installing on GitHub in another tab, the installation shows at once.
  const query = useQuery({ ...gitHubAppQuery, refetchOnWindowFocus: true })
  const failed = useUnread()(query)
  const data = query.data
  const unread = data && appHidden(data) ? t("clusterSettings.unreadRights") : failed
  if (!data && !unread) return null
  return (
    <Anchor id="github-app">
      <SettingsGroup
        title={t("clusterSettings.github")}
        action={data ? <AddAccount data={data} /> : null}
      >
        {!data || unread ? (
          <SettingLine title={t("clusterSettings.github.app")} now={unread} />
        ) : data.app ? (
          <Accounts data={data} app={data.app} editable={!data.canChange.denied} />
        ) : (
          <NoApp project={project} asked={asked} editable={!data.canChange.denied} />
        )}
      </SettingsGroup>
    </Anchor>
  )
}

/** The keys are in a Secret that not everyone may read. Without it, nobody knows if there is an App. */
const appHidden = ({ app, errors }: Schemas.GitHubApp) =>
  !app && errors.some((e) => resourceOf(e) === "secrets")

function AddAccount({ data }: { data: Schemas.GitHubApp }) {
  const t = useT()
  const href = data.app?.installUrl
  if (!href || data.canChange.denied || !data.installations?.length) return null
  return (
    <External href={href} size="xs">
      {t("clusterSettings.github.add")}
    </External>
  )
}

function NoApp({
  project,
  asked,
  editable,
}: {
  project?: string
  asked: boolean
  editable: boolean
}) {
  const t = useT()
  return (
    <SettingLine
      title={t("clusterSettings.github.none")}
      now={t("clusterSettings.github.noneHint")}
      button={t("clusterSettings.github.connect")}
      startOpen={editable && asked}
      drawer={editable ? (close) => <ConnectDrawer project={project} onClose={close} /> : undefined}
    />
  )
}

function ConnectDrawer({ project, onClose }: { project?: string; onClose: () => void }) {
  const t = useT()
  const cluster = useQuery(clusterQuery).data
  const [name, setName] = useState(() => appName(cluster?.name ?? "cluster"))
  const [forOrganization, setForOrganization] = useState(false)
  const [organization, setOrganization] = useState("")
  const [webhook, setWebhook] = useState("")
  const start = useMutation({
    mutationFn: () =>
      startManifest({
        name: name.trim(),
        organization: forOrganization ? organization.trim() : "",
        webhookUrl: webhook.trim(),
        redirectUrl: `${window.location.origin}${CALLBACK_PATH}`,
      }),
    onSuccess: (formUrl) => {
      rememberProject(project)
      window.location.assign(formUrl)
    },
  })
  const named = !forOrganization || organization.trim() !== ""
  const ready = named && !nameProblem(name) && !webhookProblem(webhook)
  const submit = () => {
    if (ready && !start.isPending) start.mutate()
  }
  return (
    <FormDrawer
      title={t("clusterSettings.github.connect")}
      onClose={onClose}
      footer={
        <ReviewFooter
          onCancel={onClose}
          onReview={submit}
          disabled={!ready || start.isPending}
          note={t("clusterSettings.github.back")}
          label={t("githubApp.continue")}
        />
      }
    >
      <ReviewForm onReview={submit}>
        <RadioGroup
          aria-label={t("clusterSettings.github.whose")}
          value={forOrganization ? "organization" : "own"}
          onValueChange={(next) => setForOrganization(next === "organization")}
        >
          <RadioOption value="own" label={t("clusterSettings.github.own")} />
          <RadioOption
            value="organization"
            label={t("clusterSettings.github.organization")}
            description={t("clusterSettings.github.organizationHint")}
          />
        </RadioGroup>
        {forOrganization ? (
          <FormField label={t("clusterSettings.github.organizationName")}>
            <Input
              mono
              value={organization}
              placeholder="acme"
              autoComplete="off"
              spellCheck={false}
              onChange={(event) => setOrganization(event.target.value)}
            />
          </FormField>
        ) : null}
        <p className="text-xs text-secondary">{t("clusterSettings.github.makes", name.trim())}</p>
        <NameAndWebhook name={name} setName={setName} webhook={webhook} setWebhook={setWebhook} />
        {start.isError ? <Problem error={start.error} /> : null}
      </ReviewForm>
    </FormDrawer>
  )
}

/** What most people leave as it is: the App's name on GitHub, and where GitHub reports a push. */
function NameAndWebhook({
  name,
  setName,
  webhook,
  setWebhook,
}: {
  name: string
  setName: (name: string) => void
  webhook: string
  setWebhook: (webhook: string) => void
}) {
  const t = useT()
  const naming = nameProblem(name)
  return (
    <Collapsible>
      <CollapsibleTrigger variant="disclosure">
        <CaretRightIcon aria-hidden="true" />
        {t("clusterSettings.github.more")}
      </CollapsibleTrigger>
      <CollapsibleContent>
        <div className="flex flex-col gap-4 pt-4">
          <FormField
            label={t("githubApp.field.name")}
            hint={t("githubApp.field.nameHint")}
            errors={naming ? [t(`githubApp.problem.name.${naming}`)] : []}
          >
            <Input value={name} onChange={(event) => setName(event.target.value)} />
          </FormField>
          <FormField
            label={t("notify.optional", t("githubApp.field.webhook"))}
            hint={t("githubApp.field.webhookHint")}
            errors={webhookProblem(webhook) ? [t("githubApp.problem.webhook")] : []}
          >
            <Input
              mono
              value={webhook}
              placeholder="https://builder.example.com/hooks/github-app"
              autoComplete="off"
              spellCheck={false}
              onChange={(event) => setWebhook(event.target.value)}
            />
          </FormField>
        </div>
      </CollapsibleContent>
    </Collapsible>
  )
}

/** The accounts the App is installed on, who may use each, and the App itself. */
function Accounts({
  data,
  app,
  editable,
}: {
  data: Schemas.GitHubApp
  app: Schemas.GitHubAppView
  editable: boolean
}) {
  const t = useT()
  const [grant, setGrant] = useState<Grant>()
  return (
    <>
      {data.builderUpdate ? <UpdateBuilder update={data.builderUpdate} /> : null}
      {data.installationsProblem ? (
        <div className="p-4">
          <Problem problem={data.installationsProblem} />
        </div>
      ) : data.installations?.length === 0 ? (
        <NotInstalled href={editable ? app.installUrl : undefined} />
      ) : (
        data.installations?.map((installation) => (
          <AccountRow
            key={installation.id}
            installation={installation}
            editable={editable}
            outdated={Boolean(data.builderUpdate)}
            onReview={(namespaces) => setGrant({ installation, namespaces })}
          />
        ))
      )}
      <SettingLine
        title={t("clusterSettings.github.app")}
        now={t(app.webhook ? "clusterSettings.github.pushes" : "clusterSettings.github.polls")}
      >
        {app.htmlUrl ? <External href={app.htmlUrl}>{t("githubApp.open")}</External> : null}
      </SettingLine>
      {grant ? <ReviewGrant {...grant} onClose={() => setGrant(undefined)} /> : null}
    </>
  )
}

function UpdateBuilder({ update }: { update: Schemas.BuilderUpdate }) {
  const t = useT()
  return (
    <SettingLine
      title={t("clusterSettings.github.updateBuilder")}
      now={t("clusterSettings.github.updateBuilderHint", update.needed)}
      health="warn"
    >
      <Link to="/cluster/components" className={buttonVariants({ variant: "outline", size: "sm" })}>
        {t("clusterSettings.github.components")}
      </Link>
    </SettingLine>
  )
}

function ReviewGrant({ installation: i, namespaces, onClose }: Grant & { onClose: () => void }) {
  const t = useT()
  return (
    <GitHubAppPlanDialog
      title={
        i.missing
          ? t("githubApp.revokeInstallation", i.id)
          : t("clusterSettings.github.who", i.account)
      }
      action={t("plan.apply")}
      plan={grantPlanQuery({ installationId: i.id, namespaces })}
      onDone={onClose}
      onClose={onClose}
    />
  )
}

function NotInstalled({ href }: { href?: string }) {
  const t = useT()
  return (
    <SettingLine
      title={t("clusterSettings.github.nowhere")}
      now={t("clusterSettings.github.nowhereHint")}
    >
      {href ? <External href={href}>{t("githubApp.install")}</External> : null}
    </SettingLine>
  )
}

function grantedTo(t: Translate, i: Installation): string {
  if (i.everyNamespace) return t("clusterSettings.github.everyProject")
  const namespaces = projectsIn(i, "granted")
  if (namespaces.length === 0) return t("clusterSettings.github.noProject")
  return t("clusterSettings.github.projects", t("common.list", namespaces))
}

function AccountRow({
  installation: i,
  editable,
  outdated,
  onReview,
}: {
  installation: Installation
  editable: boolean
  /** Zeabur Builder has to be updated before a list with projects can be saved. */
  outdated: boolean
  onReview: (namespaces: string[]) => void
}) {
  const t = useT()
  if (i.missing)
    return (
      <SettingLine
        title={t("githubApp.missingInstallation", i.id)}
        now={grantedTo(t, i)}
        health="warn"
      >
        {editable ? (
          <Button size="sm" variant="outline" onClick={() => onReview([])}>
            {t("githubApp.revoke")}
          </Button>
        ) : null}
      </SettingLine>
    )
  const unsaved = i.everyNamespace ? [] : projectsIn(i, "unsaved")
  return (
    <SettingLine
      title={<span translate="no">{i.account}</span>}
      now={
        unsaved.length > 0
          ? t("clusterSettings.github.saveOnce", t("common.list", unsaved))
          : grantedTo(t, i)
      }
      health={unsaved.length > 0 ? "warn" : undefined}
      button={t("githubApp.choose")}
      drawer={
        editable
          ? (close) => (
              <GrantDrawer
                installation={i}
                outdated={outdated}
                onClose={close}
                onReview={(namespaces) => {
                  close()
                  onReview(namespaces)
                }}
              />
            )
          : undefined
      }
    />
  )
}

const grantNote = {
  granted: undefined,
  unsaved: "clusterSettings.github.unsaved",
  recreated: "clusterSettings.github.recreated",
  gone: "clusterSettings.github.gone",
} as const

function GrantDrawer({
  installation,
  outdated,
  onClose,
  onReview,
}: {
  installation: Installation
  outdated: boolean
  onClose: () => void
  onReview: (namespaces: string[]) => void
}) {
  const t = useT()
  const legend = useId()
  const projects = useQuery(projectsQuery).data
  const choices = grantChoices(
    (projects?.items ?? []).filter((p) => p.adopted && !p.system).map((p) => p.name),
    installation.grants.map((g) => g.namespace),
  )
  const states = new Map(installation.grants.map((g) => [g.namespace, g.state]))
  const [chosen, setChosen] = useState(() => projectsIn(installation, "granted", "unsaved"))
  const toggle = (name: string, on: boolean) =>
    setChosen((c) => (on ? [...c, name] : c.filter((n) => n !== name)))
  const blocked = outdated && chosen.length > 0
  const review = () => {
    if (!blocked) onReview([...chosen].sort())
  }
  return (
    <FormDrawer
      title={t("clusterSettings.github.who", installation.account)}
      onClose={onClose}
      footer={
        <ReviewFooter
          onCancel={onClose}
          onReview={review}
          disabled={blocked}
          note={blocked ? t("clusterSettings.github.updateFirst") : undefined}
        />
      }
    >
      <ReviewForm onReview={review}>
        <p id={legend} className="text-sm text-secondary">
          {t("clusterSettings.github.grantHint")}
        </p>
        <Card variant="list" role="group" aria-labelledby={legend}>
          {choices.map((name) => (
            <GrantChoice
              key={name}
              name={name}
              state={states.get(name)}
              checked={chosen.includes(name)}
              onChange={(on) => toggle(name, on)}
            />
          ))}
        </Card>
        <div className="flex flex-wrap items-center justify-between gap-3">
          <p className="text-xs text-secondary">
            {t(
              `githubApp.selection.${installation.repositorySelection === "all" ? "all" : "selected"}`,
            )}
          </p>
          <External href={installation.settingsUrl}>{t("clusterSettings.github.repos")}</External>
        </div>
      </ReviewForm>
    </FormDrawer>
  )
}

function GrantChoice({
  name,
  state,
  checked,
  onChange,
}: {
  name: string
  state?: Schemas.GitHubGrantState
  checked: boolean
  onChange: (checked: boolean) => void
}) {
  const t = useT()
  const note = state && grantNote[state]
  return (
    <label className="flex min-w-0 items-center gap-3 px-4 py-3 type-body text-main">
      <Checkbox checked={checked} disabled={state === "gone"} onCheckedChange={onChange} />
      <span className="flex min-w-0 flex-col">
        <span className="truncate" translate="no">
          {name}
        </span>
        {note ? <span className="text-xs text-secondary">{t(note)}</span> : null}
      </span>
    </label>
  )
}

const settingsRoute = getRouteApi("/cluster/settings")

// The project whose Git form led here, kept through GitHub's manifest flow, which takes the
// browser to GitHub and back.
const RETURN_KEY = "zeabur.github-app.project"

function rememberProject(project: string | undefined) {
  try {
    if (project) window.sessionStorage.setItem(RETURN_KEY, project)
    else window.sessionStorage.removeItem(RETURN_KEY)
  } catch {
    // Storage unavailable: the page offers no way back to the project.
  }
}

function rememberedProject(): string | undefined {
  try {
    return window.sessionStorage.getItem(RETURN_KEY) ?? undefined
  } catch {
    return undefined
  }
}

/** The App, and what GitHub answers after making it: the page's search. */
export function GitHubSettings() {
  const { code, state, ...search } = settingsRoute.useSearch()
  const project = search.project ?? (code ? rememberedProject() : undefined)
  // On the way back from GitHub, the review of what it made comes first.
  const asked = project !== undefined && !code && !state
  return (
    <>
      {project ? <BackToProject project={project} /> : null}
      <Callback code={code} state={state} project={project} />
      <DeployFromGitHub project={project} asked={asked} />
    </>
  )
}

function Callback({ code, state, project }: { code?: string; state?: string; project?: string }) {
  const t = useT()
  const navigate = useNavigate()
  if (!code && !state) return null
  if (!code || !state)
    return (
      <Alert variant="warn">
        <WarningIcon aria-hidden="true" />
        <AlertDescription>{t("githubApp.callback.missing")}</AlertDescription>
      </Alert>
    )
  const back = () =>
    void navigate({ to: "/cluster/settings", search: { project }, hash: "github-app" })
  return (
    <GitHubAppPlanDialog
      title={t("githubApp.plan.save")}
      action={t("githubApp.plan.save")}
      plan={conversionPlanQuery({ code, state })}
      onDone={back}
      onClose={back}
    />
  )
}

function BackToProject({ project }: { project: string }) {
  const t = useT()
  const open = useOpenAdd()
  return (
    <div className="flex min-w-0 flex-wrap items-center gap-x-4 gap-y-2 rounded-lg border border-main bg-card px-3 py-2.5">
      <p className="min-w-0 flex-1 type-meta text-muted-foreground">
        {t("githubApp.return.body", project)}
      </p>
      <Button
        size="sm"
        variant="outline"
        onClick={() => {
          rememberProject(undefined)
          open(project, "git")
        }}
      >
        {t("githubApp.return.action")}
      </Button>
    </div>
  )
}

const continueRoute = getRouteApi("/cluster/github-app/continue")

/** Cluster → Settings → GitHub, between the form and GitHub: sends the manifest to GitHub. Only this page
 * may post forms to GitHub, so the way here loads a new page. */
export function GitHubAppContinuePage() {
  const t = useT()
  const { state = "" } = continueRoute.useSearch()
  const form = useQuery({ ...manifestFormQuery(state), enabled: state !== "" })
  const expired = state === "" || (form.error instanceof ApiError && form.error.status === 400)
  return (
    <ClusterFrame tab="settings">
      <Section id="github-app" title={t("githubApp.title")}>
        {expired ? (
          <Expired />
        ) : isUnread(form) ? (
          <Problem error={form.error} />
        ) : form.data ? (
          <ManifestForm form={form.data} />
        ) : null}
      </Section>
    </ClusterFrame>
  )
}

function ManifestForm({ form }: { form: Schemas.GitHubManifestForm }) {
  const t = useT()
  return (
    <form method="post" action={form.action} className={formBox}>
      <p className="type-body">{t("githubApp.handoff.body")}</p>
      <dl className="grid grid-cols-pairs gap-x-6 gap-y-1.5 type-body">
        <dt className="text-muted-foreground">{t("githubApp.field.name")}</dt>
        <dd className="truncate">{form.name}</dd>
        <dt className="text-muted-foreground">{t("githubApp.handoff.account")}</dt>
        <dd className="truncate">{form.organization || t("githubApp.handoff.personal")}</dd>
      </dl>
      <input type="hidden" name="manifest" value={form.manifest} />
      <div className="flex justify-end gap-2">
        <a href={CALLBACK_PATH} className={buttonVariants({ size: "sm", variant: "ghost" })}>
          {t("clusterBackups.cancel")}
        </a>
        <Button size="sm" type="submit">
          <GithubLogoIcon aria-hidden="true" data-icon="inline-start" />
          {t("githubApp.continue")}
        </Button>
      </div>
    </form>
  )
}

function Expired() {
  const t = useT()
  return (
    <div className="flex flex-wrap items-center justify-between gap-3">
      <p className="type-body">{t("githubApp.handoff.expired")}</p>
      <a href={CALLBACK_PATH} className={buttonVariants({ size: "sm", variant: "outline" })}>
        {t("githubApp.create")}
      </a>
    </div>
  )
}
