import { useQuery } from "@tanstack/react-query"
import { useId, useState, type ReactNode } from "react"
import ArrowLeftIcon from "~icons/ph/arrow-left"
import ArrowSquareOutIcon from "~icons/ph/arrow-square-out"
import CaretRightIcon from "~icons/ph/caret-right"

import * as zeabur from "@/api/zeabur"
import {
  clusterQuery,
  deployedTemplatesQuery,
  templateReadmeQuery,
  templatesQuery,
} from "@/api/queries"
import {
  ObjectSettings,
  SettingsFooter,
  useSettingsPage,
  useObjectDraft,
  type SettingsPage,
} from "./template-settings"
import { ReleaseSettings, releaseBlocked } from "./template-history"
import { releaseChanges, restorePlan } from "@/model/template-release"
import { Segmented } from "@/components/bits"
import { Readme } from "@/components/add/template-readme"
import { FormField, TrimmedInput } from "@/components/form-field"
import { InstallAlert } from "@/components/install-alert"
import { PlanDrawer } from "@/components/plan/plan-drawer"
import { usePlanStep, type PlanStepState } from "@/components/plan/planner"
import { useI18n, useT, type Translate } from "@/i18n"
import { useQuantityFormat } from "@/lib/quantity"
import {
  deployProblems,
  deployedValues,
  emptySecret,
  heldSecrets,
  newSecretProblem,
  startSecrets,
  suggestedSecretName,
  type NewSecrets,
  type ProjectSecret,
  filterTemplates,
  listed,
  missing,
  groupWords,
  inputBlocks,
  startValues,
  inputWords,
  riskWords,
  summaryWords,
  taglineWords,
  templateChanges,
  templateReview,
  type AppTemplate,
  type TemplateGroup,
  type TemplateInput,
  licenseNames,
} from "@/model/app-templates"
import { suggestedHost } from "@/model/image-service"
import type { DeployedTemplate, TemplateReadme } from "@/api/zeabur"
import { Alert, AlertDescription } from "@zeabur-oss/design-system/components/alert"
import { Button } from "@zeabur-oss/design-system/components/button"
import { Select } from "@zeabur-oss/design-system/components/select"
import { Card } from "@zeabur-oss/design-system/components/card"
import {
  Collapsible,
  CollapsibleContent,
  CollapsibleTrigger,
} from "@zeabur-oss/design-system/components/collapsible"
import { Input } from "@zeabur-oss/design-system/components/input"
import { memoryOf, millicoresOf } from "@/lib/amount"

/** Keep the upgrade form mounted while its Secrets are reviewed and created separately. */
function useSecretStep(project: string, planner: PlanStepState, footer: ReactNode) {
  const t = useT()
  const [busy, setBusy] = useState(false)
  const [finish, setFinish] = useState<() => void>()
  const step = usePlanStep(
    project,
    () => setBusy(true),
    () => {
      setBusy(false)
      finish?.()
      setFinish(undefined)
    },
    () => setBusy(false),
  )
  function review(changes: zeabur.Change[], done: () => void) {
    setFinish(() => done)
    step.plan({
      title: t("add.createTemplateSecrets"),
      changes,
      notes: [t("add.secretBeforeUpgrade")],
    })
  }
  return {
    step: step.asked ? step : planner,
    footer: busy ? t("plan.applying") : footer,
    busy,
    review,
  }
}

export function TemplateDrawer({ project, onClose }: { project: string; onClose: () => void }) {
  const t = useT()
  const { locale } = useI18n()
  const { list, picked, installed, existing, copies, deployed, pick, setCreating, setInstance } =
    useTemplateSelection(project)
  const formId = useId()
  const page = useSettingsPage()
  const planner = usePlanStep(project, onClose)
  const footer = (
    <DrawerFooter
      page={page}
      blocked={releaseBlocked(installed)}
      formId={picked ? formId : undefined}
      onBack={() => pick(undefined)}
      onClose={onClose}
    />
  )
  const catalog =
    !picked && list ? (
      <TemplateList
        items={listed(list.items)}
        deployed={new Set(deployed?.map((d) => d.template))}
        onPick={pick}
      />
    ) : null
  const showForm = picked && deployed
  const creation = useSecretStep(project, planner, footer)
  return (
    <PlanDrawer
      step={creation.step}
      onClose={onClose}
      {...heading(t, locale, project, page, picked, installed)}
      footer={creation.footer}
    >
      <div inert={creation.busy} className="contents">
        {showForm ? (
          <>
            <div hidden={!!page.target}>
              <CopyPicker
                canAdd={picked.inputs.some(isCopyName)}
                copies={copies}
                value={installed}
                onCreate={setCreating}
                onChange={setInstance}
              />
            </div>
            <DeployForm
              key={formKey(picked, installed)}
              id={formId}
              project={project}
              template={picked}
              installed={installed}
              existing={existing}
              planner={planner}
              reviewSecrets={creation.review}
              page={page}
            />
          </>
        ) : null}
        {catalog}
      </div>
    </PlanDrawer>
  )
}

function useTemplateSelection(project: string) {
  const list = useQuery(templatesQuery).data
  const [pickedId, setPickedId] = useState<string>()
  const [instance, setInstance] = useState<string>()
  const [creating, setCreating] = useState(false)
  const picked = list?.items.find((item) => item.id === pickedId)
  const { deployed, copies, installed, existing } = useInstalls(
    project,
    pickedId,
    instance,
    creating,
  )
  const pick = (id?: string) => {
    setPickedId(id)
    setInstance(undefined)
    setCreating(false)
  }
  return { list, picked, installed, existing, copies, deployed, pick, setCreating, setInstance }
}

/** The drawer's title and description: the list's, or the picked template's. */
const heading = (
  t: Translate,
  locale: string,
  project: string,
  page: SettingsPage,
  picked?: AppTemplate,
  installed?: DeployedTemplate,
) =>
  page.target
    ? {
        title: page.target.label ?? page.target.title,
        description: page.target.yaml ? page.target.title : picked?.name,
      }
    : picked
      ? { title: formTitle(t, picked, installed), description: taglineWords(picked, locale) }
      : { title: t("add.templatesTitle"), description: t("add.templatesBody", project) }

/**
 * The installs of the template `id` in `project`, and the one the form upgrades: `instance`, or
 * the first. The form starts from the install's values, so it waits for the list of installs;
 * when the list fails to load, it deploys.
 */
function useInstalls(
  project: string,
  id: string | undefined,
  instance: string | undefined,
  creating: boolean,
) {
  const installs = useQuery(deployedTemplatesQuery(project))
  const deployed = installs.isError ? [] : installs.data?.items
  const copies = deployed?.filter((d) => d.template === id) ?? []
  const selected = copies.find((d) => d.instance === instance) ?? copies[0]
  return {
    deployed,
    copies,
    installed: creating ? undefined : selected,
    existing: creating ? copies.map((c) => c.instance) : [],
  }
}

const isCopyName = (i: TemplateInput) => i.name === "name" && !i.generate && !i.namesSecret

/** Which of a template's installs the form upgrades, by the name of each, when it has several. */
function CopyPicker({
  canAdd,
  onCreate,
  copies,
  value,
  onChange,
}: {
  canAdd: boolean
  onCreate: (create: boolean) => void
  copies: DeployedTemplate[]
  value?: DeployedTemplate
  onChange: (instance: string) => void
}) {
  const t = useT()
  if (!copies.length || (!canAdd && copies.length < 2)) return null
  return (
    <div className="mb-4 flex flex-col items-start gap-3">
      {canAdd && (
        <Segmented
          label={t("add.copyAction")}
          value={value ? "update" : "create"}
          options={[
            { value: "update", label: t("add.updateCopy") },
            { value: "create", label: t("add.newCopy") },
          ]}
          onChange={(mode) => onCreate(mode === "create")}
        />
      )}
      {value && copies.length > 1 ? (
        <FormField label={t("add.templateCopy")}>
          <Select
            size="sm"
            value={value.instance}
            translate="no"
            onValueChange={onChange}
            items={copies.map((c) => ({ value: c.instance, label: c.instance }))}
          />
        </FormField>
      ) : (
        <p className="type-meta text-secondary">
          {value ? t("add.updateTarget", value.instance) : t("add.copyHint")}
        </p>
      )}
    </div>
  )
}

/** Cancel, and Back and Review when the form `formId` is open. */
function DrawerFooter({
  blocked,
  page,
  formId,
  onBack,
  onClose,
}: {
  page: SettingsPage
  blocked: boolean
  formId?: string
  onBack: () => void
  onClose: () => void
}) {
  const t = useT()
  if (page.target && formId) return <SettingsFooter id={formId} page={page} />
  return (
    <div className="flex w-full flex-wrap items-center gap-2">
      {formId ? (
        <Button variant="ghost" size="sm" className="-ml-3" onClick={onBack}>
          <ArrowLeftIcon aria-hidden="true" data-icon="inline-start" />
          {t("add.templateBack")}
        </Button>
      ) : null}
      <div className="ml-auto flex gap-2">
        <Button variant="ghost" size="sm" onClick={onClose}>
          {t("edit.cancel")}
        </Button>
        {formId ? (
          <Button size="sm" type="submit" form={formId} disabled={page.waiting || blocked}>
            {t("edit.review")}
          </Button>
        ) : null}
      </div>
    </div>
  )
}

function TemplateList({
  items,
  deployed,
  onPick,
}: {
  items: AppTemplate[]
  deployed: Set<string>
  onPick: (id: string) => void
}) {
  const t = useT()
  const { locale } = useI18n()
  const [query, setQuery] = useState("")
  const shown = filterTemplates(items, query, locale)
  return (
    <div className="flex flex-col gap-3">
      <Input
        size="sm"
        type="search"
        value={query}
        placeholder={t("add.templateFilter")}
        aria-label={t("add.templateFilter")}
        autoComplete="off"
        autoFocus
        onChange={(event) => setQuery(event.target.value)}
      />
      {shown.length === 0 ? (
        <p className="type-meta text-muted-foreground">{t("add.templateNoMatch", query.trim())}</p>
      ) : (
        <Card variant="list">
          {shown.map((template) => (
            <TemplateRow
              key={template.id}
              template={template}
              deployed={deployed.has(template.id)}
              onPick={onPick}
            />
          ))}
        </Card>
      )}
    </div>
  )
}

function TemplateRow({
  template,
  deployed,
  onPick,
}: {
  template: AppTemplate
  deployed: boolean
  onPick: (id: string) => void
}) {
  const t = useT()
  const { locale } = useI18n()
  const q = useQuantityFormat()
  const absent = missing(template)
  return (
    <button
      type="button"
      data-testid={`template-${template.id}`}
      className="flex w-full items-center gap-3 px-4 py-3 text-left outline-none hover:bg-v2-surface-hover focus-visible:bg-v2-surface-hover"
      onClick={() => onPick(template.id)}
    >
      <span className="flex min-w-0 flex-1 flex-col gap-0.5">
        <span className="text-sm font-medium text-main" translate="no">
          {template.name}
        </span>
        <span className="type-body text-secondary">{taglineWords(template, locale)}</span>
        {deployed ? (
          <span className="type-meta text-muted-foreground">{t("add.templateDeployed")}</span>
        ) : null}
        <span className="type-meta text-muted-foreground">
          {t(
            "add.templateNeeds",
            q.cpu(millicoresOf(template.requests) ?? 0),
            q.memory(memoryOf(template.requests) ?? 0),
          )}
        </span>
        {absent.length > 0 ? (
          <span className="type-meta text-warn-strong">
            {t(
              "add.installFirst",
              t(
                "common.list",
                absent.map((r) => r.name),
              ),
            )}
          </span>
        ) : null}
      </span>
      <CaretRightIcon className="size-4 shrink-0 text-muted-foreground" aria-hidden="true" />
    </button>
  )
}

function useReleaseForm(
  id: string,
  template: AppTemplate,
  installed: DeployedTemplate | undefined,
  planner: PlanStepState,
) {
  const t = useT()
  const [record, setRecord] = useState(true)
  const [restore, setRestore] = useState(0)
  const controls = (
    <ReleaseSettings
      installed={installed}
      record={record}
      onRecord={setRecord}
      restore={restore}
      onRestore={setRestore}
    />
  )
  if (releaseBlocked(installed)) return { override: controls }
  if (restore && installed)
    return {
      override: (
        <form
          className="mb-5 flex flex-col gap-4"
          id={id}
          onSubmit={(event) => {
            event.preventDefault()
            planner.plan(restorePlan(t, installed, template.revision, restore))
          }}
        >
          {controls}
        </form>
      ),
    }
  return { record, controls }
}

function useDeploymentSettings(
  id: string,
  project: string,
  template: AppTemplate,
  installed: DeployedTemplate | undefined,
  form: ReturnType<typeof useDeployInputs>,
  page: SettingsPage,
) {
  const { values, host, problems } = form
  const change = previewInput(template, values, host, !!installed || problems.blocked)
  const state = useObjectDraft(project, change, page)
  const settings = change ? (
    <ObjectSettings template={template} project={project} state={state} id={id} page={page} />
  ) : null

  return { settings, state }
}

function DeployForm({
  id,
  project,
  template,
  installed,
  existing,
  planner,
  reviewSecrets,
  page,
}: {
  id: string
  project: string
  template: AppTemplate
  /** The install of the template in the project: the form upgrades it. */
  installed?: DeployedTemplate
  existing: string[]
  planner: PlanStepState
  page: SettingsPage
  reviewSecrets: ReturnType<typeof useSecretStep>["review"]
}) {
  const t = useT()
  const { locale } = useI18n()
  const readme = useQuery(templateReadmeQuery(template.id, locale))
  const form = useDeployInputs(project, template, existing, installed)
  const { values, fresh, setFresh, host, problems, setTried, domains } = form
  const { settings, state } = useDeploymentSettings(id, project, template, installed, form, page)
  const release = useReleaseForm(id, template, installed, planner)
  if (release.override) return release.override
  const { record, controls } = release
  const review = () => {
    setTried(true)
    if (problems.blocked || state.blocked) return
    const request = templateReview(template, values, host.trim(), fresh, !!installed)
    if (request.secret)
      return reviewSecrets(request.changes, () =>
        setFresh((current) => withoutCreated(current, request.secret, fresh)),
      )
    planner.plan({
      title: formTitle(t, template, installed),
      notes: Object.values(state.draft?.notes ?? {}).flat(),
      changes: releaseChanges(
        request.changes,
        state.draft?.patches ?? {},
        record,
        installed?.releaseRevision,
      ),
    })
  }

  return (
    <>
      <form
        id={page.target ? undefined : id}
        className={page.target ? "hidden" : "mb-5 flex flex-col gap-4"}
        onSubmit={(event) => {
          event.preventDefault()
          review()
        }}
      >
        <About template={template} guideLink={readme.isError} />
        {controls}
        <UpgradeBody installed={installed} fresh={fresh} />
        <Requirements template={template} issuer={domains.clusterIssuer} />
        <Risks template={template} />
        {readme.data ? <Guide readme={readme.data} /> : null}
        <DeploymentFields template={template} form={form} />
      </form>
      {settings}
    </>
  )
}

function DeploymentFields({
  template,
  form,
}: {
  template: AppTemplate
  form: ReturnType<typeof useDeployInputs>
}) {
  const { values, setValues, fresh, setFresh, host, setTypedHost, secrets, shown, domains } = form
  return (
    <fieldset className="flex min-w-0 flex-col gap-4">
      {template.needsDomain ? (
        <DomainField
          host={host}
          domains={domains}
          problem={shown?.domain}
          onChange={setTypedHost}
        />
      ) : null}
      {inputBlocks(template).map((block, _, blocks) => {
        const fields = block.inputs.map((input) => {
          const setValue = (value: string) => setValues((v) => ({ ...v, [input.name]: value }))
          return input.namesSecret ? (
            <SecretField
              key={input.name}
              template={template}
              input={input}
              value={values[input.name] ?? ""}
              fresh={fresh[input.name]}
              secrets={secrets}
              problem={shown?.inputs[input.name]}
              emptyKeys={shown?.emptyKeys[input.name] ?? []}
              onChange={(value, keys) => {
                setValue(value)
                setFresh((f) => ({
                  ...Object.fromEntries(Object.entries(f).filter(([name]) => name !== input.name)),
                  ...(keys ? { [input.name]: keys } : {}),
                }))
              }}
            />
          ) : (
            <InputField
              key={input.name}
              input={input}
              value={values[input.name] ?? ""}
              problem={shown?.inputs[input.name]}
              onChange={setValue}
            />
          )
        })
        return block.group && blocks.length > 1 ? (
          <InputGroup key={block.group.name} group={block.group}>
            {fields}
          </InputGroup>
        ) : (
          fields
        )
      })}
    </fieldset>
  )
}

function withoutCreated(current: NewSecrets, key: string, reviewed: NewSecrets) {
  if (current[key] !== reviewed[key]) return current
  const next = { ...current }
  delete next[key]
  return next
}

function useDeployInputs(
  project: string,
  template: AppTemplate,
  existing: string[],
  installed?: DeployedTemplate,
) {
  const domains = useQuery(clusterQuery).data?.domains ?? {}
  const [values, setValues] = useState(() => firstValues(template, installed))
  const [fresh, setFresh] = useState<NewSecrets>(() => (installed ? {} : startSecrets(template)))
  const [typedHost, setTypedHost] = useState(() => installed?.domain ?? undefined)
  const [tried, setTried] = useState(false)
  const secrets = useProjectSecrets(project, template)
  const host = typedHost ?? suggestedHost(template.id, project, domains.suffixes?.[0])
  const problems = deployProblems(
    template,
    values,
    host,
    domains.clusterIssuer,
    fresh,
    secrets.map((s) => s.name),
    existing,
  )
  const shown = tried ? problems : undefined
  return {
    values,
    setValues,
    fresh,
    setFresh,
    host,
    setTypedHost,
    secrets,
    problems,
    shown,
    setTried,
    domains,
  }
}

function previewInput(
  template: AppTemplate,
  values: Record<string, string>,
  host: string,
  blocked: boolean,
) {
  if (blocked) return undefined
  return templateChanges(template, values, host.trim()).find((c) => c.op === "template")
}

const formKey = (template: AppTemplate, installed?: DeployedTemplate) =>
  `${template.id}/${installed?.instance ?? ""}/${installed?.releaseRevision ?? ""}`

const formTitle = (t: Translate, template: AppTemplate, installed?: DeployedTemplate) =>
  t(installed ? "add.templateUpgrade" : "add.templateDeploy", template.name)

/** The form starts with what the install was given, or empty for a deploy. */
const firstValues = (template: AppTemplate, installed?: DeployedTemplate) =>
  installed ? deployedValues(template, installed) : startValues(template)

function UpgradeBody({ installed, fresh }: { installed?: DeployedTemplate; fresh: NewSecrets }) {
  const t = useT()
  if (!installed) return null
  return (
    <>
      <p className="type-body text-secondary">{t("add.templateUpgradeBody")}</p>
      {Object.keys(fresh).length > 0 ? (
        <p className="type-body text-secondary">{t("add.secretBeforeUpgrade")}</p>
      ) : null}
    </>
  )
}

/** The components the cluster lacks, a missing issuer, and the components Zeabur cannot see. */
function Requirements({ template, issuer }: { template: AppTemplate; issuer?: string | null }) {
  const t = useT()
  const unknown = template.requires.filter((r) => r.state === "unknown")
  return (
    <>
      {missing(template).length > 0 ? <Missing template={template} /> : null}
      {template.needsClusterIssuer && !issuer ? (
        <Alert variant="warn">
          <AlertDescription>{t("add.templateNoIssuer")}</AlertDescription>
        </Alert>
      ) : null}
      {unknown.length > 0 ? (
        <p className="type-meta text-muted-foreground">
          {t(
            "add.templateUnknown",
            t(
              "common.list",
              unknown.map((r) => r.name),
            ),
          )}
        </p>
      ) : null}
    </>
  )
}

function DomainField({
  host,
  domains,
  problem,
  onChange,
}: {
  host: string
  domains: { suffixes?: string[] | null; clusterIssuer?: string | null }
  problem?: "empty" | "invalid"
  onChange: (host: string) => void
}) {
  const t = useT()
  const suffixed = !!domains.suffixes?.length
  return (
    <FormField
      label={t("add.publicUrl")}
      hint={
        <>
          {suffixed ? null : <span className="block">{t("add.hostHint")}</span>}
          {domains.clusterIssuer ? (
            <span className="block">{t("add.https", domains.clusterIssuer)}</span>
          ) : null}
        </>
      }
      errors={problem ? [t(`add.problem.host.${problem}`)] : []}
    >
      <TrimmedInput
        size="sm"
        mono
        inputMode="url"
        value={host}
        placeholder={suffixed ? undefined : "app.example.com"}
        autoComplete="off"
        spellCheck={false}
        onValue={onChange}
      />
    </FormField>
  )
}

/** The template's README, folded. */
function Guide({ readme }: { readme: TemplateReadme }) {
  const t = useT()
  const { locale } = useI18n()
  const english = readme.language !== locale
  return (
    <Collapsible>
      <CollapsibleTrigger variant="disclosure" data-testid="template-guide">
        <CaretRightIcon aria-hidden="true" />
        {t("add.templateGuide")}
      </CollapsibleTrigger>
      <CollapsibleContent>
        <div className="pt-2" lang={english ? "en" : undefined}>
          <Readme blocks={readme.blocks} />
        </div>
      </CollapsibleContent>
    </Collapsible>
  )
}

/** The licences and links; the setup guide's link only when the README cannot be shown. */
function About({ template, guideLink }: { template: AppTemplate; guideLink: boolean }) {
  const t = useT()
  const { names, joined, text } = licenseNames(template.license)
  const licenses =
    joined === "mixed" ? text : joined === "or" ? names.join(" / ") : t("common.list", names)
  return (
    <div className="flex flex-wrap items-center gap-x-3 gap-y-1">
      <span className="type-meta text-muted-foreground" translate="no">
        {licenses}
      </span>
      {guideLink && template.documentation ? (
        <OutLink href={template.documentation}>{t("add.templateGuide")}</OutLink>
      ) : null}
      <OutLink href={template.homepage}>{t("settings.homepage")}</OutLink>
    </div>
  )
}

function OutLink({ href, children }: { href: string; children: string }) {
  const t = useT()
  return (
    <a
      href={href}
      target="_blank"
      rel="noreferrer noopener"
      className="inline-flex items-center gap-1 text-xs text-muted-foreground hover:text-foreground"
    >
      {children}
      <ArrowSquareOutIcon className="size-3" aria-hidden="true" />
      <span className="sr-only">{t("settings.opensInNewTab")}</span>
    </a>
  )
}

function Missing({ template }: { template: AppTemplate }) {
  const t = useT()
  const absent = missing(template)
  const components = absent.flatMap((r) => (r.component ? [{ id: r.component, name: r.name }] : []))
  return (
    <InstallAlert
      variant="warn"
      title={t(
        "add.installFirst",
        t(
          "common.list",
          absent.map((r) => r.name),
        ),
      )}
      text={t("add.templateMissingBody", absent.length > 1)}
      components={components}
    />
  )
}

/** What the template's author says to know before deploying it; the conclusion, then the notes. */
function Risks({ template }: { template: AppTemplate }) {
  const t = useT()
  const { locale } = useI18n()
  if (template.risks.length === 0) return null
  const summary = summaryWords(template, locale)
  return (
    <Collapsible>
      <CollapsibleTrigger variant="disclosure">
        <CaretRightIcon aria-hidden="true" />
        {t("add.templateRisks", template.risks.length)}
      </CollapsibleTrigger>
      <CollapsibleContent>
        <p className="pt-1 type-meta text-muted-foreground">{t("add.templateRisksBody")}</p>
        {summary ? (
          <p className="pt-2 type-body text-main" lang={summary.english ? "en" : undefined}>
            {summary.text}
          </p>
        ) : null}
        <ul className="flex flex-col gap-3 pt-2">
          {template.risks.map((r) => {
            const words = riskWords(r, locale)
            return (
              <li
                key={r.risk}
                className="flex flex-col gap-0.5"
                lang={words.english ? "en" : undefined}
                translate={words.english ? "no" : undefined}
              >
                <span className="type-body text-main">{words.risk}</span>
                <span className="type-meta text-secondary">
                  <span className="font-medium">{t("add.templateRiskFix")}</span> {words.mitigation}
                </span>
              </li>
            )
          })}
        </ul>
      </CollapsibleContent>
    </Collapsible>
  )
}

/** A group of the template's inputs, under its label and description. */
function InputGroup({ group, children }: { group: TemplateGroup; children: ReactNode }) {
  const { locale } = useI18n()
  const words = groupWords(group, locale)
  const id = useId()
  return (
    <fieldset aria-describedby={id} className="flex min-w-0 flex-col gap-4 pt-2">
      <legend className="float-left w-full type-heading text-main">{words.label}</legend>
      <p id={id} className="-mt-3 type-meta text-muted-foreground">
        {words.description}
      </p>
      {children}
    </fieldset>
  )
}

function InputField({
  input,
  value,
  problem,
  onChange,
}: {
  input: TemplateInput
  value: string
  problem?: InputProblem
  onChange: (value: string) => void
}) {
  const t = useT()
  const { locale } = useI18n()
  const words = inputWords(input, locale)
  const fallback = input.schema.default == null ? undefined : String(input.schema.default)
  const choices = inputChoices(input, fallback, t)
  return (
    <FormField
      label={
        <span className="flex items-center gap-2">
          <span>{words.label}</span>
          {input.required ? null : (
            <span className="font-normal text-muted-foreground">{t("add.templateOptional")}</span>
          )}
        </span>
      }
      hint={
        fallback === undefined
          ? words.description
          : `${words.description} ${t("add.templateInputDefault", fallback)}`
      }
      errors={inputErrors(input, value, problem, t)}
    >
      {choices ? (
        <Select
          size="sm"
          value={value || (fallback ?? "")}
          onValueChange={onChange}
          items={choices}
        />
      ) : (
        <TrimmedInput
          size="sm"
          mono
          value={value}
          placeholder={fallback}
          autoComplete="off"
          spellCheck={false}
          onValue={onChange}
        />
      )}
    </FormField>
  )
}

type InputProblem = ReturnType<typeof newSecretProblem>

function secretChoices(
  input: TemplateInput,
  secrets: readonly ProjectSecret[],
  value: string,
  fresh: boolean,
  t: Translate,
) {
  const keys = input.secretKeys ?? []
  const held = heldSecrets(input, secrets)
  const offered = value && !fresh && !held.includes(value) ? [value, ...held] : held
  const keysOf = (name: string) => secrets.find((s) => s.name === name)?.keys ?? keys
  return [
    ...(input.required ? [] : [{ value: "", label: t("add.templateInputUnset") }]),
    ...offered.map((name) => ({ value: name, label: `${name} (${keysOf(name).join(", ")})` })),
    ...(keys.length > 0 ? [{ value: NEW, label: t("vars.moveNew") }] : []),
  ]
}

function secretNameErrors(problem: InputProblem, t: Translate) {
  if (problem === "empty") return [t("add.templateInputEmpty")]
  if (problem === "invalid") return [t("vars.badSecretName")]
  if (problem === "taken") return [t("vars.secretExists")]
  return []
}

const NEW = "\u0000new"

/** The project's Secrets by name and keys, when the template has an input that names one. The
 * list never holds a value. */
function useProjectSecrets(project: string, template: AppTemplate): readonly ProjectSecret[] {
  const query = useQuery({
    queryKey: ["project", project, "secret-keys"],
    queryFn: async ({ signal }) => await zeabur.listSecretKeys(project, { signal }),
    enabled: template.inputs.some((i) => i.namesSecret),
  })
  return query.data?.items ?? []
}

/** An input that names a Secret: the project's Secrets that hold its keys, or a new one. */
function SecretField({
  template,
  input,
  value,
  fresh,
  secrets,
  problem,
  emptyKeys,
  onChange,
}: {
  template: AppTemplate
  input: TemplateInput
  value: string
  /** The new Secret's values by key, when the person makes one. */
  fresh?: Record<string, string>
  secrets: readonly ProjectSecret[]
  problem?: InputProblem
  emptyKeys: readonly string[]
  onChange: (value: string, fresh?: Record<string, string>) => void
}) {
  const t = useT()
  const { locale } = useI18n()
  const words = inputWords(input, locale)
  const keys = input.secretKeys ?? []
  const items = secretChoices(input, secrets, value, !!fresh, t)
  const nameErrors = secretNameErrors(problem, t)
  return (
    <div className="flex flex-col gap-3">
      <FormField
        label={
          <span className="flex items-center gap-2">
            <span>{words.label}</span>
            {input.required ? null : (
              <span className="font-normal text-muted-foreground">{t("add.templateOptional")}</span>
            )}
          </span>
        }
        hint={t("add.templateSecretHint")}
        errors={fresh ? [] : nameErrors}
      >
        <Select
          size="sm"
          value={fresh ? NEW : value}
          onValueChange={(choice) =>
            choice === NEW
              ? onChange(suggestedSecretName(template, input), emptySecret(input))
              : onChange(choice)
          }
          items={items}
        />
      </FormField>
      {fresh ? (
        <div className="flex flex-col gap-3 border-l border-border pl-3">
          <FormField label={t("vars.moveNewName")} errors={nameErrors}>
            <TrimmedInput
              size="sm"
              mono
              value={value}
              autoComplete="off"
              spellCheck={false}
              onValue={(name) => onChange(name, fresh)}
            />
          </FormField>
          {keys.map((key) => (
            <FormField
              key={key}
              label={t("add.templateSecretValue")}
              hint={<span className="font-mono">{key}</span>}
              errors={emptyKeys.includes(key) ? [t("add.templateInputEmpty")] : []}
            >
              <Input
                size="sm"
                type="password"
                autoComplete="new-password"
                value={fresh[key] ?? ""}
                onChange={(event) => onChange(value, { ...fresh, [key]: event.target.value })}
              />
            </FormField>
          ))}
        </div>
      ) : null}
    </div>
  )
}

/** The select's items for an input with choices; an optional one without a default can be unset. */
function inputChoices(input: TemplateInput, fallback: string | undefined, t: Translate) {
  const choices = input.schema.enum ?? (input.schema.type === "boolean" ? [true, false] : undefined)
  if (!choices) return undefined
  const items = choices.map((choice) => ({ value: String(choice), label: String(choice) }))
  if (input.required || fallback !== undefined) return items
  return [{ value: "", label: t("add.templateInputUnset") }, ...items]
}

function inputErrors(input: TemplateInput, value: string, problem: InputProblem, t: Translate) {
  if (problem === "empty") return [t("add.templateInputEmpty")]
  if (problem === "taken") return [t("add.copyTaken")]
  if (problem === "invalid") return [expected(input, value, t)]
  return []
}

/** What a value must look like, for a value its schema refuses. */
function expected(input: TemplateInput, value: string, t: Translate) {
  const schema = input.schema
  if (schema.enum || schema.type === "boolean") return t("add.templateInputChoice")
  if (schema.type === "integer")
    return t("add.templateInputNumber", schema.minimum ?? undefined, schema.maximum ?? undefined)
  if (schema.maxLength != null && [...value].length > schema.maxLength)
    return t("add.templateInputLength", schema.maxLength)
  return t("add.templateInputInvalid", schema.pattern ?? "")
}
