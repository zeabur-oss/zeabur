import { useNavigate, useRouter, type LinkProps } from "@tanstack/react-router"
import { useEffect, useRef, useState } from "react"

import type { Schemas } from "@/api/client"
import type { DeployedTemplate } from "@/api/zeabur"
import { DeployLayout, FieldCard, WillBeCreated, type Made } from "@/components/add/deploy-layout"
import {
  MoreSettings,
  RequiredFields,
  useTemplateInputs,
  type TemplateInputs,
} from "@/components/add/template-fields"
import { ReleaseSettings } from "@/components/add/template-history"
import { LinkButton, TemplateLinks } from "@/components/add/template-links"
import { Requirements } from "@/components/add/template-notices"
import {
  Conflicts,
  ObjectDrawer,
  ObjectList,
  ServiceSettings,
  useObjectDraft,
} from "@/components/add/template-settings"
import { SwitchField } from "@/components/input-field"
import { useDeploy } from "@/components/plan/deploy"
import { FormDrawer } from "@/components/plan/plan-drawer"
import { usePlanner } from "@/components/plan/planner"
import { Problem } from "@/components/problem"
import { useI18n, useT, type Translate } from "@/i18n"
import { memoryOf, millicoresOf } from "@/lib/amount"
import { databaseLink, objectStorageLink, serviceLink } from "@/lib/place"
import { useQuantityFormat } from "@/lib/quantity"
import {
  taglineWords,
  templateChanges,
  unready,
  upgradeReview,
  type AppTemplate,
  type NewSecrets,
} from "@/model/app-templates"
import { engineName } from "@/model/databases"
import { madeBy } from "@/model/deploy"
import { releaseChanges, restorePlan } from "@/model/template-release"
import { Button } from "@zeabur-oss/design-system/components/button"

/** Where a deployed template is seen: its main service, or the database or store it is. */
function placeOf(project: string, template: AppTemplate, name?: string): LinkProps {
  if (template.main) return serviceLink(project, template.main)
  const [store] = template.services
  if (!store?.engine) return { to: "/projects/$project", params: { project } }
  const made = { name: name || store.name, engine: store.engine }
  return store.engine === "seaweedfs"
    ? objectStorageLink(project, made)
    : databaseLink(project, made)
}

/** Deploys the template with one press. `existing` names the copies the project holds. */
export function DeployTemplate({
  project,
  template,
  existing,
}: {
  project: string
  template: AppTemplate
  existing: readonly string[]
}) {
  const t = useT()
  const navigate = useNavigate()
  const router = useRouter()
  const inputs = useTemplateInputs(project, template, existing)
  const { form, check, values, host, fresh, name, domains } = inputs
  const [record, setRecord] = useState(true)
  const [listed, setListed] = useState(false)
  const [rendered] = templateChanges(template, values, host).filter((c) => c.op === "template")
  const objects = useObjectDraft(project, rendered, listed)
  const place = placeOf(project, template, values.name)
  const deployment = useDeploy(project, () => void navigate(place))
  const lacking = unready(template, domains.clusterIssuer)

  const submit = () => {
    if (!check() || lacking || objects.blocked) return
    const { draft } = objects
    void deployment.deploy({
      title: t("add.templateDeploy", name || template.name),
      notes: Object.values(draft?.notes ?? {}).flat(),
      view: router.buildLocation(place).href,
      changes: releaseChanges(
        templateChanges(template, values, host, fresh, name),
        draft?.patches ?? {},
        record,
      ),
    })
  }

  return (
    <>
      <form
        ref={form}
        noValidate
        onSubmit={(event) => {
          event.preventDefault()
          submit()
        }}
      >
        <DeployLayout
          aside={
            <>
              <Creation inputs={inputs} />
              <Button
                type="submit"
                loading={deployment.deploying}
                disabled={lacking || objects.blocked}
              >
                {t("action.deploy")}
              </Button>
              <TemplateLinks template={template}>
                <LinkButton
                  onClick={() => {
                    if (check()) setListed(true)
                  }}
                >
                  {t("deploy.yaml")}
                </LinkButton>
              </TemplateLinks>
            </>
          }
        >
          <Refusal problem={deployment.refusal} />
          <Requirements template={template} issuer={domains.clusterIssuer} />
          <Conflicts state={objects} />
          <FieldCard>
            <RequiredFields inputs={inputs} />
            <MoreSettings inputs={inputs}>
              <SwitchField
                label={t("add.recordRelease")}
                description={t("add.recordNote")}
                checked={record}
                onChange={setRecord}
              />
              <ServiceSettings template={template} state={objects} mayOpen={check} />
            </MoreSettings>
          </FieldCard>
        </DeployLayout>
      </form>
      {/* Outside the form: React passes a submit in a drawer on to the form that renders it. */}
      {listed ? (
        <FormDrawer
          title={t("deploy.yamlTitle")}
          description={template.name}
          footer={undefined}
          onClose={() => setListed(false)}
        >
          <ObjectList state={objects} />
        </FormDrawer>
      ) : null}
      <ObjectDrawer project={project} state={objects} />
      {deployment.dialog}
    </>
  )
}

/** Why the server refused the deploy, brought into view. */
function Refusal({ problem }: { problem: ReturnType<typeof useDeploy>["refusal"] }) {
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

/** The services, databases and domain a deploy makes, and what they ask of the cluster. */
function Creation({ inputs }: { inputs: TemplateInputs }) {
  const t = useT()
  const { locale } = useI18n()
  const q = useQuantityFormat()
  const { template, values, name, host, domains } = inputs
  const { first, stores, others } = madeBy(template)
  const items: Made[] = [
    { name: name || values.name || first || template.name, detail: taglineWords(template, locale) },
    ...stores.map((store) => ({ name: store.name, detail: storeWords(store.engine, t) })),
    ...besides(others, t),
  ]
  if (template.needsDomain && host)
    items.push({
      name: host,
      detail: t(domains.clusterIssuer ? "deploy.domainHttps" : "deploy.domainHttp"),
    })
  const cpu = q.cpu(millicoresOf(template.requests) ?? 0)
  const memory = q.memory(memoryOf(template.requests) ?? 0)
  return <WillBeCreated items={items} needs={t("add.templateNeeds", cpu, memory)} />
}

const storeWords = (engine: Schemas.StoreEngine, t: Translate) =>
  engine === "seaweedfs" ? t("deploy.storage") : t("deploy.database", engineName(engine))

/** The services beside the main one: one by its name, more as a count. */
function besides(names: readonly string[], t: Translate): Made[] {
  if (names.length === 0) return []
  if (names.length === 1) return [{ name: names[0], detail: t("deploy.helper") }]
  return [{ name: t("deploy.helpers", names.length), detail: t("common.list", [...names]) }]
}

/** Upgrades an install, or restores one of its earlier versions, through a review. */
export function UpgradeTemplate({
  project,
  template,
  installed,
}: {
  project: string
  template: AppTemplate
  installed: DeployedTemplate
}) {
  const t = useT()
  const navigate = useNavigate()
  const inputs = useTemplateInputs(project, template, [], installed)
  const { form, check, values, host, fresh, setFresh, domains } = inputs
  const [restore, setRestore] = useState(0)
  const place = placeOf(project, template, values.name)
  const planner = usePlanner(project, () => void navigate(place), true)
  const secrets = useSecretStep(project)
  const lacking = unready(template, domains.clusterIssuer)

  const review = () => {
    if (restore) {
      planner.plan(restorePlan(t, installed, template.revision, restore))
      return
    }
    if (!check() || lacking) return
    const { secret, changes } = upgradeReview(template, values, host, fresh)
    if (secret) {
      secrets.review(changes, () => setFresh((now) => withoutCreated(now, secret, fresh)))
      return
    }
    planner.plan({
      title: t("add.templateUpgrade", template.name),
      changes: releaseChanges(changes, {}, false, installed.releaseRevision),
    })
  }

  if (installed.releaseUnreadable)
    return (
      <p role="alert" className="type-body text-main">
        {t("add.releaseUnreadable")}
      </p>
    )
  return (
    <form
      ref={form}
      noValidate
      onSubmit={(event) => {
        event.preventDefault()
        review()
      }}
    >
      <DeployLayout
        aside={
          <>
            <Button type="submit" loading={secrets.busy} disabled={lacking && !restore}>
              {t("edit.review")}
            </Button>
            <TemplateLinks template={template} />
          </>
        }
      >
        {restore ? null : <Requirements template={template} issuer={domains.clusterIssuer} />}
        <FieldCard>
          <ReleaseSettings installed={installed} restore={restore} onRestore={setRestore} />
          {restore ? null : (
            <>
              <p className="type-body text-secondary">
                {t("add.templateUpgradeBody")}
                {Object.keys(fresh).length > 0 ? (
                  <span className="block">{t("add.secretBeforeUpgrade")}</span>
                ) : null}
              </p>
              <RequiredFields inputs={inputs} upgrading />
              <MoreSettings inputs={inputs} />
            </>
          )}
        </FieldCard>
      </DeployLayout>
      {planner.dialog}
      {secrets.dialog}
    </form>
  )
}

/** Creates a new Secret through its own review before the upgrade that names it. */
function useSecretStep(project: string) {
  const t = useT()
  const [busy, setBusy] = useState(false)
  const created = useRef<() => void>(undefined)
  const planner = usePlanner(
    project,
    () => {
      setBusy(false)
      created.current?.()
    },
    true,
    { onConfirmed: () => setBusy(true), onFailed: () => setBusy(false) },
  )
  const review = (changes: Parameters<typeof planner.plan>[0]["changes"], done: () => void) => {
    created.current = done
    planner.plan({
      title: t("add.createTemplateSecrets"),
      changes,
      notes: [t("add.secretBeforeUpgrade")],
    })
  }
  return { busy, dialog: planner.dialog, review }
}

function withoutCreated(current: NewSecrets, key: string, reviewed: NewSecrets) {
  if (current[key] !== reviewed[key]) return current
  const { [key]: _, ...others } = current
  return others
}
