import { type ComponentProps, lazy, Suspense } from "react"

import type { Schemas } from "@/api/client"
import { DocsLink } from "@/components/docs-link"
import { FormField } from "@/components/form-field"
import { InputField, InputGroup } from "@/components/input-field"
import { StorageClassField, useStorage } from "@/components/storage-class"
import { useI18n, useT, type Translate, writeSentence } from "@/i18n"
import { type Fields, givenLayer, givenSecret, type Values } from "@/model/component-plan"
import {
  differences,
  fieldOf,
  isLayer,
  pathsOf,
  setInput,
  valueIn,
  withValue,
} from "@/model/component-settings"
import {
  choicesOf,
  inputBlocks,
  inputProblem,
  inputWords,
  textOf,
  type TemplateInput,
} from "@/model/inputs"
import { classNamed } from "@/model/storage"
import { Button } from "@zeabur-oss/design-system/components/button"
import { Skeleton } from "@zeabur-oss/design-system/components/skeleton"

const MapInput = lazy(() => import("@/components/map-input").then((m) => ({ default: m.MapInput })))

type InputsProps = {
  fields: Fields
  focus?: string
  values: Values
  checked: boolean
  onChange: (values: Values) => void
}

const withLayer = (values: Values, release: Schemas.ComponentRelease, layer: unknown): Values => ({
  ...values,
  [release.component]: {
    ...values[release.component],
    releases: {
      ...values[release.component]?.releases,
      [release.release]: layer as Record<string, unknown>,
    },
  },
})

/** Carry only edits made since the drawer opened onto the latest settings. */
export function keepEdits(base: Fields, draft: Values, current: Fields): Values {
  let kept = draft
  for (const release of base.releases) {
    const given = givenLayer(draft, release)
    const now = current.releases.find(
      (r) => r.component === release.component && r.release === release.release,
    )
    if (!now || !isLayer(given)) continue
    const layer = differences(release.layer, given).reduce(
      (next, path) => withValue(next, path, valueIn(given, path)),
      now.layer,
    )
    kept = withLayer(kept, release, layer)
  }
  return kept
}

/** The draft of a suggested number, unless the person or the catalog already has as much. */
export function suggestedDraft(
  plan: Fields | undefined,
  component: string,
  name: string | undefined,
  value: number | undefined,
): Values {
  const input = plan?.forms[component]?.inputs.find((i) => i.name === name)
  if (!plan || value === undefined || input?.schema.type !== "integer") return {}
  if (inputProblem(input, String(value))) return {}
  const releases = plan.releases.filter((r) => r.component === component && r.patches[input.name])
  const { text, fallback } = fieldOf(releases, {}, input)
  if (text || Number(fallback) >= value) return {}
  return releases.reduce(
    (draft, r) => withLayer(draft, r, setInput(r, r.layer, input, String(value))),
    {} as Values,
  )
}

const wordsOf = (t: Translate, { summary, detail }: Schemas.ReleaseProblem) =>
  (summary && writeSentence(t, summary)) ?? detail

export function MainInputs(props: InputsProps) {
  const { fields } = props
  const t = useT()
  const forms = Object.entries(fields.forms)
  return (
    <>
      {fields.releases.map((r) => (
        <div key={r.component + "/" + r.release} className="contents">
          {r.generated.map((path) => (
            <p key={path} className="type-body text-secondary">
              {t("components.registryAddress")}{" "}
              <code translate="no">{textOf(valueIn(r.layer, path.split(".")))}</code>
            </p>
          ))}
          {r.problems.filter(isUpgrade).map((problem) => (
            <div key={problem.at} className="flex flex-col gap-1">
              <p role="alert" className="type-body text-pretty text-destructive">
                {wordsOf(t, problem)}
              </p>
              {problem.summary?.key === VELERO_LOCATION ? (
                <DocsLink page="upgrade/catalog-v4" anchor="velero">
                  {t("components.moveLocation")}
                </DocsLink>
              ) : (
                <DocsLink product="builder" page="operations/upgrade-ai-builder">
                  {t("components.keepAgent")}
                </DocsLink>
              )}
            </div>
          ))}
        </div>
      ))}
      {forms.map(([component, form]) => {
        const inputs = form.inputs.filter(
          (input) => secretOf(fields, component, input)?.state !== "kept",
        )
        if (!inputs.length) return null
        return (
          <section key={component} className="flex flex-col gap-4">
            {forms.length > 1 ? (
              <h3 className="type-body font-medium text-main" translate="no">
                {component}
              </h3>
            ) : null}
            {inputBlocks(inputs, form.groups).map(({ group, inputs: rows }) => (
              <InputGroup key={group?.name ?? ""} group={group}>
                {rows.map((input) => (
                  <ComponentField {...props} key={input.name} component={component} input={input} />
                ))}
              </InputGroup>
            ))}
          </section>
        )
      })}
    </>
  )
}

const secretOf = (fields: Fields, component: string, input: TemplateInput) =>
  fields.secrets.find((s) => s.component === component && s.input === input.name)

function ComponentField(props: InputsProps & { component: string; input: TemplateInput }) {
  const { fields, values, checked, onChange, component, input } = props
  const secret = secretOf(fields, component, input)
  if (secret) {
    const value = givenSecret(values, secret) ?? ""
    return (
      <InputField
        input={input}
        value={value}
        problem={
          checked && (value || secret.state !== "kept") ? inputProblem(input, value) : undefined
        }
        onChange={(next) =>
          onChange({
            ...values,
            [component]: {
              ...values[component],
              secrets: { ...values[component]?.secrets, [secret.key]: next },
            },
          })
        }
      />
    )
  }
  const releases = fields.releases.filter((r) => r.component === component && r.patches[input.name])
  if (!releases.length || releases.some((r) => !isLayer(givenLayer(values, r) ?? r.layer)))
    return null
  return <ReleaseField {...props} releases={releases} />
}

/** An input that `releases` take in their values. */
function ReleaseField({
  focus,
  values,
  checked,
  onChange,
  input,
  releases,
}: InputsProps & { input: TemplateInput; releases: Schemas.ComponentRelease[] }) {
  const t = useT()
  const { text, fallback, refused } = fieldOf(releases, values, input)
  const set = (next: string) =>
    onChange(
      releases.reduce(
        (draft, r) =>
          withLayer(draft, r, setInput(r, givenLayer(draft, r) ?? r.layer, input, next)),
        values,
      ),
    )
  const Field = input.name === "storageClass" ? StorageClassInput : InputField
  return (
    <div className="flex flex-col items-stretch gap-1">
      <Field
        focus={focus === input.name}
        input={input}
        value={text}
        fallback={fallback}
        offered={choicesOf(input, text || fallback)}
        problem={checked ? inputProblem(input, text || fallback) : undefined}
        refused={checked && refused ? wordsOf(t, refused) : undefined}
        onChange={set}
      />
      {text && text !== fallback ? (
        <div>
          <Button size="sm" variant="link" onClick={() => set("")}>
            {t("components.useDefault")}
          </Button>
        </div>
      ) : null}
    </div>
  )
}

function StorageClassInput(props: ComponentProps<typeof InputField>) {
  const { locale } = useI18n()
  const storage = useStorage("kube-system")
  const held = props.value || props.fallback
  if (!classNamed(storage, held) || props.problem || props.refused) return <InputField {...props} />
  const words = inputWords(props.input, locale)
  return (
    <>
      <StorageClassField
        label={words.label}
        storage={storage}
        value={held || undefined}
        onChange={props.onChange}
      />
      <p className="type-meta text-secondary">{words.description}</p>
    </>
  )
}

/** The keys a person gave that the cluster holds, to replace them. */
function StoredKeys(props: InputsProps) {
  const t = useT()
  return Object.entries(props.fields.forms).flatMap(([component, form]) =>
    form.inputs
      .filter(
        (input) => !input.generate && secretOf(props.fields, component, input)?.state === "kept",
      )
      .map((input) => (
        <div key={`${component}/${input.name}`} className="flex flex-col gap-1">
          <ComponentField {...props} component={component} input={input} />
          <p className="type-meta text-secondary">{t("components.keptSecret")}</p>
        </div>
      )),
  )
}

export function OtherInputs(props: InputsProps) {
  return (
    <>
      <StoredKeys {...props} />
      <ReleaseEditors {...props} />
    </>
  )
}

function ReleaseEditors({ fields, values, checked, onChange }: InputsProps) {
  const t = useT()
  return fields.releases.map((release) => (
    <FormField
      key={release.component + "/" + release.release}
      label={
        fields.releases.length > 1
          ? t("components.yaml") + t("common.sep") + release.release
          : t("components.yaml")
      }
      hint={
        release.inline
          ? t("components.inputsHint", Object.keys(release.patches).join(", "))
          : t("components.releaseHint")
      }
      errors={
        checked ? editorProblems(fields, release, values).map((problem) => wordsOf(t, problem)) : []
      }
    >
      <Suspense fallback={<Skeleton variant="card" className="h-24 w-full" />}>
        <MapInput
          label={release.release}
          value={givenLayer(values, release) ?? release.layer}
          onValue={(layer) => onChange(withLayer(values, release, layer))}
        />
      </Suspense>
    </FormField>
  ))
}

const VELERO_LOCATION = "problem.summary.veleroLocation"

const isUpgrade = (p: Schemas.ReleaseProblem) =>
  p.summary?.key === VELERO_LOCATION || p.summary?.key === "problem.summary.builderAgent"

export const isOtherRefused = (fields: Fields, values: Values) =>
  fields.releases.some((r) => editorProblems(fields, r, values).length > 0)

function editorProblems(fields: Fields, release: Schemas.ComponentRelease, values: Values) {
  const inputs = fields.forms[release.component]?.inputs ?? []
  const said = inputs.flatMap((input) => {
    const { text, fallback, refused } = fieldOf([release], values, input)
    return refused || inputProblem(input, text || fallback)
      ? pathsOf(release, input.name).map((p) => p.join("."))
      : []
  })
  return release.problems.filter((p) => !isUpgrade(p) && !said.includes(p.at))
}
