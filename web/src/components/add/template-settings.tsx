import CaretRightIcon from "~icons/ph/caret-right"
import { useEffect, useMemo, useState, lazy, Suspense } from "react"
import { previewTemplate, type TemplateView, type TemplateChange } from "@/api/zeabur"
import { Problem } from "@/components/problem"
import { Sheet } from "@/components/section"
import { SettingRow } from "@/components/settings-rows"
import { useT } from "@/i18n"
import type { Target, Overrides, Rendered, renderDraft } from "@/model/template-draft"
import { Button } from "@zeabur-oss/design-system/components/button"
import {
  Collapsible,
  CollapsibleTrigger,
  CollapsibleContent,
} from "@zeabur-oss/design-system/components/collapsible"

const Editor = lazy(() =>
  import("./template-objects").then((m) => ({ default: m.TemplateObjects })),
)

export function useSettingsPage() {
  const [target, open] = useState<Target>()
  const [waiting, setWaiting] = useState(false)
  return { target, open, waiting, setWaiting, close: () => open(undefined) }
}
export type SettingsPage = ReturnType<typeof useSettingsPage>

export function SettingsFooter({ page, id }: { page: SettingsPage; id: string }) {
  const t = useT()
  return (
    <div className="flex w-full justify-end gap-2">
      <Button size="sm" variant="ghost" onClick={page.close}>
        {t("edit.cancel")}
      </Button>
      <Button size="sm" form={id} disabled={page.waiting} type="submit">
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

export function useObjectDraft(
  project: string,
  change: TemplateChange | undefined,
  page: SettingsPage,
) {
  const t = useT()
  const [overrides, save] = useState<Overrides>({})
  const [all, setAll] = useState(false)
  const requested = !!page.target || all || Object.keys(overrides).length > 0
  const { result, retry } = usePreview(project, JSON.stringify(change), requested)
  const draft = useMemo(
    () => (result && "objects" in result ? result.render(result.objects, overrides, t) : undefined),
    [result, overrides, t],
  )
  const pending = Object.keys(overrides).length > 0 && !draft
  const blocked = pending || !!draft?.conflicts.length
  const waiting = page.target ? !draft || !openTarget(draft, page.target) : !!change && blocked
  const { setWaiting } = page
  useEffect(() => {
    setWaiting(waiting)
    return () => setWaiting(false)
  }, [waiting, setWaiting])
  return {
    draft,
    all,
    setAll,
    overrides,
    save,
    retry,
    result,
    pending,
    blocked,
  }
}

type State = ReturnType<typeof useObjectDraft>
type Props = { state: State; page: SettingsPage }

function openTarget(draft: Rendered, target: Target) {
  if (target.keys.length) return target
  const match = draft.services.find((service) => service.title === target.title)
  if (match) return match
  if (draft.services.length === 1) return draft.services[0]
  return undefined
}

export function ObjectSettings({
  project,
  state,
  page,
  id,
  template,
}: { project: string; id: string; template: TemplateView } & Props) {
  const t = useT()
  const { draft, result } = state
  if (result && "error" in result && (state.all || state.pending || page.target))
    return (
      <>
        <Problem error={result.error} />
        <Button type="button" variant="outline" size="sm" onClick={state.retry}>
          {t("common.retry")}
        </Button>
      </>
    )
  if (page.target) {
    if (!draft) return <Loading />
    const target = openTarget(draft, page.target)
    if (!target) return <p role="alert">{t("add.serviceChanged")}</p>
    return (
      <Suspense fallback={<Loading />}>
        <Editor
          project={project}
          target={target}
          draft={draft}
          overrides={state.overrides}
          id={id}
          onDone={(next) => {
            state.save(next)
            page.close()
          }}
        />
      </Suspense>
    )
  }
  return (
    <section className="flex flex-col gap-3">
      {draft && <Conflicts draft={draft} state={state} page={page} />}
      {state.pending ? <Loading /> : <Services draft={draft} page={page} template={template} />}
      <AllObjects draft={draft} page={page} state={state} />
      {draft && !state.blocked && <ExportOverlay draft={draft} />}
    </section>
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

function Services({
  draft,
  page,
  template,
}: {
  draft?: Rendered
  page: SettingsPage
  template: TemplateView
}) {
  const t = useT()
  const services: Target[] =
    draft?.services ?? template.services.map((s) => ({ title: s.name, keys: [] }))
  if (!services.length) return null
  return (
    <>
      <h3 className="text-sm font-medium">{t("add.deployServices")}</h3>
      <Sheet>
        {services.map((service) => {
          const notes = service.keys.flatMap((key) => draft?.notes[key] ?? [])
          const conflict = service.keys.some((key) => draft?.conflicts.includes(key))
          const label = serviceLabel(service.title, template)
          return (
            <SettingRow
              className="px-5 max-sm:flex-row max-sm:items-center"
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
                size="sm"
                variant="outline"
                disabled={conflict}
                aria-label={t("add.configureService", label)}
                onClick={() => page.open({ ...service, label: t("add.configureService", label) })}
              >
                {t("tab.settings")}
              </Button>
            </SettingRow>
          )
        })}
      </Sheet>
    </>
  )
}

function AllObjects({ draft, page, state }: { draft?: Rendered } & Props) {
  const t = useT()
  return (
    <Collapsible open={state.all} onOpenChange={state.setAll}>
      <CollapsibleTrigger variant="disclosure">
        <CaretRightIcon aria-hidden="true" />
        {draft ? t("add.allObjects", Object.keys(draft.objects).length) : t("add.browseObjects")}
      </CollapsibleTrigger>
      <CollapsibleContent>
        {draft ? (
          <Sheet>
            {Object.keys(draft.objects).map((key) => (
              <SettingRow
                key={key}
                className="px-5 max-sm:flex-row max-sm:items-center"
                label={
                  <span translate="no" className="break-all">
                    {key.split("/").slice(-2).join("/")}
                  </span>
                }
                description={draft.notes[key]?.join(" ")}
              >
                <Button
                  type="button"
                  size="sm"
                  variant="ghost"
                  onClick={() =>
                    page.open({ title: key, label: t("add.editYaml"), keys: [key], yaml: true })
                  }
                >
                  {t("add.editYaml")}
                </Button>
              </SettingRow>
            ))}
          </Sheet>
        ) : (
          <Loading />
        )}
      </CollapsibleContent>
    </Collapsible>
  )
}

function Conflicts({ draft, page, state }: { draft: Rendered } & Props) {
  const t = useT()
  return draft.conflicts.map((key) => {
    const exists = key in draft.objects
    return (
      <section key={key} role="alert" className="flex flex-col gap-2">
        <span className="break-all font-medium" translate="no">
          {key}
        </span>
        <p className="text-fail-strong">
          {exists ? t("add.changedObject") : t("add.removedObject")}
        </p>
        <details>
          <summary>{t("add.previousYaml")}</summary>
          <pre className="overflow-auto" translate="no">
            {state.overrides[key].text}
          </pre>
        </details>
        <div className="flex gap-2">
          {exists && (
            <Button
              type="button"
              size="sm"
              variant="outline"
              onClick={() =>
                page.open({ title: key, label: t("add.editYaml"), keys: [key], yaml: true })
              }
            >
              {t("add.editYaml")}
            </Button>
          )}
          <Button
            type="button"
            size="sm"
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

function ExportOverlay({ draft }: { draft: Rendered }) {
  const t = useT()
  const [failed, setFailed] = useState(false)
  if (Object.keys(draft.objects).some((k) => k.split("/").at(-2) === "Secret"))
    return <p className="type-meta text-secondary">{t("add.exportSecret")}</p>
  return (
    <details>
      <summary className="cursor-pointer text-sm">{t("add.exportKustomize")}</summary>
      <p className="type-meta text-secondary my-2">{t("add.exportNotice")}</p>
      <Button
        type="button"
        size="sm"
        variant="outline"
        onClick={async () => {
          try {
            const { downloadOverlay } = await import("@/model/template-export")
            downloadOverlay(draft)
            setFailed(false)
          } catch {
            setFailed(true)
          }
        }}
      >
        {t("add.exportZip")}
      </Button>
      {failed && (
        <p role="alert" className="text-fail-strong">
          {t("add.exportFailed")}
        </p>
      )}
    </details>
  )
}
