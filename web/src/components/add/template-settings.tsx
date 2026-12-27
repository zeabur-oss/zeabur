import {
  Collapsible,
  CollapsibleTrigger,
  CollapsibleContent,
} from "@zeabur-oss/design-system/components/collapsible"
import { Section } from "@zeabur-oss/design-system/components/section"
import { CardRow, Card } from "@zeabur-oss/design-system/components/card"
import { useEffect, useId, useMemo, useState, lazy, Suspense } from "react"
import { previewTemplate, type TemplateView, type TemplateChange } from "@/api/zeabur"
import { DocsLink } from "@/components/docs-link"
import { FormDrawer } from "@/components/plan/plan-drawer"
import { Problem } from "@/components/problem"

import { useT } from "@/i18n"
import type { Target, Overrides, Rendered, renderDraft } from "@/model/template-draft"
import { Button } from "@zeabur-oss/design-system/components/button"

const Editor = lazy(() =>
  import("./template-objects").then((m) => ({ default: m.TemplateObjects })),
)

function SettingsFooter({ state, id }: { state: ObjectDraft; id: string }) {
  const t = useT()
  return (
    <div className="flex w-full justify-end gap-2">
      <Button variant="ghost" onClick={state.close}>
        {t("edit.cancel")}
      </Button>
      <Button form={id} disabled={state.waiting} type="submit">
        {t("link.done")}
      </Button>
    </div>
  )
}

type Result =
  | { source: string; objects: Record<string, string>; render: typeof renderDraft }
  | { source: string; error: unknown }

// Preview only the template inputs, never the Secret creations. Keep drafts local to this form.
function usePreview(project: string, source: string | undefined, requested: boolean) {
  const [result, setResult] = useState<Result>()

  useEffect(() => {
    if (!source || !requested || result?.source === source) return
    const controller = new AbortController()
    const { signal } = controller
    const timer = setTimeout(
      () => {
        const input: TemplateChange = JSON.parse(source)
        void Promise.all([
          previewTemplate(project, input, { signal }),
          import("@/model/template-draft"),
        ])
          .then(([{ objects }, { renderDraft }]) => {
            if (!signal.aborted) setResult({ source, objects, render: renderDraft })
          })
          .catch((error: unknown) => {
            if (!signal.aborted) setResult({ source, error })
          })
      },
      result?.source ? 350 : 0,
    )
    return () => {
      clearTimeout(timer)
      controller.abort()
    }
  }, [project, source, requested, result?.source])
  return {
    result: result?.source === source ? result : undefined,
    retry: () => {
      setResult(undefined)
    },
  }
}

/** The person's edits of the objects `change` renders, and the object or service whose editor is
 * open. `listed` renders them also without an edit. */
export function useObjectDraft(project: string, change: TemplateChange, listed: boolean) {
  const t = useT()
  const [target, open] = useState<Target>()
  const [overrides, save] = useState<Overrides>({})
  const edited = Object.keys(overrides).length > 0
  const { result, retry } = usePreview(
    project,
    JSON.stringify(change),
    !!target || listed || edited,
  )
  const draft = useMemo(
    () => (result && "objects" in result ? result.render(result.objects, overrides, t) : undefined),
    [result, overrides, t],
  )
  const pending = edited && !draft
  const blocked = pending || !!draft?.conflicts.length
  return {
    target,
    open,
    close: () => open(undefined),
    draft,
    overrides,
    save,
    retry,
    error: result && "error" in result ? result.error : undefined,
    pending,
    /** The edits no longer fit what the template renders, or that is not known yet. */
    blocked,
    /** The open editor has nothing to edit yet. */
    waiting: !!target && !(draft && openTarget(draft, target)),
  }
}
export type ObjectDraft = ReturnType<typeof useObjectDraft>

function openTarget(draft: Rendered, target: Target) {
  if (target.keys.length) return target
  const match = draft.services.find((service) => service.title === target.title)
  if (match) return match
  if (draft.services.length === 1) return draft.services[0]
  return undefined
}

function PreviewProblem({ state }: { state: ObjectDraft }) {
  const t = useT()
  return (
    <>
      <Problem error={state.error} />
      <Button type="button" variant="secondary" onClick={state.retry}>
        {t("common.retry")}
      </Button>
    </>
  )
}

/** The editor of one service's settings, or of one object's YAML. */
export function ObjectDrawer({ project, state }: { project: string; state: ObjectDraft }) {
  const id = useId()
  const { target } = state
  if (!target) return null
  return (
    <FormDrawer
      title={target.label ?? target.title}
      description={target.yaml ? target.title : undefined}
      onClose={state.close}
      footer={<SettingsFooter id={id} state={state} />}
    >
      <ObjectEditor id={id} project={project} state={state} target={target} />
    </FormDrawer>
  )
}

function ObjectEditor({
  id,
  project,
  state,
  target,
}: {
  id: string
  project: string
  state: ObjectDraft
  target: Target
}) {
  const t = useT()
  const { draft } = state
  if (state.error) return <PreviewProblem state={state} />
  if (!draft) return <Loading />
  const found = openTarget(draft, target)
  if (!found) return <p role="alert">{t("add.serviceChanged")}</p>
  return (
    <Suspense fallback={<Loading />}>
      <Editor
        project={project}
        target={found}
        draft={draft}
        overrides={state.overrides}
        id={id}
        onDone={(next) => {
          state.save(next)
          state.close()
        }}
      />
    </Suspense>
  )
}

function Loading() {
  const t = useT()
  return (
    <p role="status" className="type-meta text-secondary">
      {t("common.loading")}
    </p>
  )
}

function serviceLabel(name: string, template: TemplateView) {
  if (name === template.id) return template.name
  return name === "mariadb" ? "MariaDB" : name
}

/** Each service of the template with its settings, and the edits that no longer fit. */
export function ServiceSettings({
  template,
  state,
  mayOpen,
}: {
  template: TemplateView
  state: ObjectDraft
  /** Whether the form renders; it marks its problems when not. */
  mayOpen: () => boolean
}) {
  const t = useT()
  const { draft } = state
  const services: Target[] =
    draft?.services ?? template.services.map((s) => ({ title: s.name, keys: [] }))
  if (!services.length) return null
  return (
    <Section level={3} title={t("add.deployServices")}>
      {state.pending ? state.error ? <PreviewProblem state={state} /> : <Loading /> : null}
      <div className="divide-y divide-rule">
        {services.map((service) => {
          const label = serviceLabel(service.title, template)
          const notes = service.keys.flatMap((key) => draft?.notes[key] ?? [])
          const conflict = service.keys.some((key) => draft?.conflicts.includes(key))
          return (
            <CardRow
              className="max-sm:flex-row max-sm:items-center"
              key={service.keys[0] ?? service.title}
              label={
                <span translate="no" className="break-all">
                  {label}
                </span>
              }
              description={
                conflict
                  ? t("add.needsReview")
                  : notes.length
                    ? notes.map((note) => <div key={note}>{note}</div>)
                    : t("add.templateDefault")
              }
            >
              <Button
                type="button"
                variant="secondary"
                disabled={conflict}
                aria-label={t("add.configureService", label)}
                onClick={() => {
                  if (mayOpen()) state.open({ ...service, label: t("add.configureService", label) })
                }}
              >
                {t("tab.settings")}
              </Button>
            </CardRow>
          )
        })}
      </div>
    </Section>
  )
}

/** Every object the deploy writes, each with its YAML to edit. */
export function ObjectList({ state }: { state: ObjectDraft }) {
  const t = useT()
  const { draft } = state
  if (state.error) return <PreviewProblem state={state} />
  if (!draft) return <Loading />
  return (
    <div className="flex flex-col gap-4">
      <Card>
        {Object.keys(draft.objects).map((key) => (
          <CardRow
            key={key}
            className="max-sm:flex-row max-sm:items-center"
            label={
              <span translate="no" className="break-all">
                {key.split("/").slice(-2).join("/")}
              </span>
            }
            description={draft.notes[key]?.join(" ")}
          >
            <Button
              type="button"
              variant="ghost"
              className="-me-3"
              onClick={() =>
                state.open({ title: key, label: t("add.editYaml"), keys: [key], yaml: true })
              }
            >
              {t("add.editYaml")}
            </Button>
          </CardRow>
        ))}
      </Card>
      <DocsLink page="deploy/templates" anchor={t("add.exportDocsAnchor")}>
        {t("add.exportDocs")}
      </DocsLink>
    </div>
  )
}

/** The edits the template no longer takes as they are: the deploy waits until each is settled. */
export function Conflicts({ state }: { state: ObjectDraft }) {
  const t = useT()
  const { draft } = state
  return draft?.conflicts.map((key) => {
    const exists = key in draft.objects
    return (
      <section key={key} role="alert" className="flex flex-col gap-2">
        <span className="break-all font-medium" translate="no">
          {key}
        </span>
        <p className="text-fail-strong">
          {exists ? t("add.changedObject") : t("add.removedObject")}
        </p>
        <Collapsible>
          <CollapsibleTrigger>{t("add.previousYaml")}</CollapsibleTrigger>
          <CollapsibleContent>
            <pre className="overflow-auto" translate="no">
              {state.overrides[key].text}
            </pre>
          </CollapsibleContent>
        </Collapsible>
        <div className="flex gap-2">
          {exists && (
            <Button
              type="button"
              variant="secondary"
              onClick={() =>
                state.open({ title: key, label: t("add.editYaml"), keys: [key], yaml: true })
              }
            >
              {t("add.editYaml")}
            </Button>
          )}
          <Button
            type="button"
            variant="ghost"
            onClick={() => {
              const next = { ...state.overrides }
              delete next[key]
              state.save(next)
            }}
          >
            {t("add.resetObject")}
          </Button>
        </div>
      </section>
    )
  })
}
