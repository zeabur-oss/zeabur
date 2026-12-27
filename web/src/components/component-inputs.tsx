import { type ComponentProps, lazy, Suspense } from "react"

import type { Schemas } from "@/api/client"
import { FormField } from "@/components/form-field"
import { InputField, InputGroup, InputLabel, MoreInputs } from "@/components/input-field"
import { StorageClassField, useStorage } from "@/components/storage-class"
import { useI18n, useT, type Translate, writeSentence } from "@/i18n"
import {
  type Fields,
  givenLayer,
  givenSecret,
  isUpgrade,
  type Values,
} from "@/model/component-plan"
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
  componentInputs,
  inputBlocks,
  inputProblem,
  inputWords,
  type TemplateInput,
} from "@/model/inputs"
import { classNamed, offeredClasses, type ProjectStorage } from "@/model/storage"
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
    let patched = now.layer
    // Replay the whole input, including literal patches that already matched the base.
    for (const input of base.forms[release.component]?.inputs ?? []) {
      if (!release.patches[input.name]) continue
      const { text, mixed } = fieldOf([release], draft, input)
      if (!mixed && text !== fieldOf([release], {}, input).text)
        patched = setInput(now, patched, input, text)
    }
    const layer = differences(release.layer, given).reduce(
      (next, path) => withValue(next, path, valueIn(given, path)),
      patched,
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
  const { text, fallback, mixed } = fieldOf(releases, {}, input)
  if (mixed || text || Number(fallback) >= value) return {}
  return releases.reduce(
    (draft, r) => withLayer(draft, r, setInput(r, r.layer, input, String(value))),
    {} as Values,
  )
}

const wordsOf = (t: Translate, { summary, detail }: Schemas.ReleaseProblem) =>
  (summary && writeSentence(t, summary)) ?? detail

type FieldProps = ComponentProps<typeof InputField>

export function MainInputs(props: InputsProps) {
  const i18n = useI18n()
  const forms = Object.entries(props.fields.forms)
  const storage = useStorage(
    "kube-system",
    forms.some(([, form]) => form.inputs.some((i) => i.name === "storageClass")),
  )
  const hasDefault = !storage || classNamed(storage, undefined) !== undefined
  return forms.map(([component, form]) => {
    const inputs = form.inputs.flatMap((input) => {
      const field = componentField(props, component, input, i18n)
      return field ? [{ ...input, field }] : []
    })
    if (!inputs.length) return null
    const { main, more } = componentInputs(inputs, hasDefault)
    const rows = (items: typeof inputs) =>
      inputBlocks(items, form.groups).map(({ group, inputs }) => (
        <InputGroup key={group?.name ?? ""} group={group}>
          {inputs.map(({ name, field }) => (
            <ComponentField key={name} field={field} storage={storage} />
          ))}
        </InputGroup>
      ))
    return (
      <section key={component} className="flex flex-col gap-4">
        {forms.length > 1 ? (
          <h3 className="type-body font-medium text-main" translate="no">
            {component}
          </h3>
        ) : null}
        {rows(main)}
        {more.length ? (
          <MoreInputs
            focus={more.some(({ field }) => field.focus)}
            refused={more.some(({ field }) => field.problem || field.refused)}
          >
            {rows(more)}
          </MoreInputs>
        ) : null}
      </section>
    )
  })
}

/** The field of a Secret key. The cluster's own value is never shown, so a kept key has none. */
function secretField(
  { values, checked, onChange }: Pick<InputsProps, "values" | "checked" | "onChange">,
  input: TemplateInput,
  { label, description }: FieldProps["words"],
  secret: Schemas.ComponentSecret,
  focus: string | undefined,
  t: Translate,
): FieldProps {
  const { component, key } = secret
  const kept = secret.state === "kept"
  const value = givenSecret(values, secret) ?? ""
  const shown = kept ? { ...input, required: false } : input
  const source = kept
    ? t("components.keptSecret")
    : input.generate
      ? t("components.generatedSecret")
      : undefined
  return {
    input: shown,
    words: { label, description: t("common.sentences", [description, source]) },
    focus: focus === input.name,
    value,
    problem: checked ? inputProblem(shown, value) : undefined,
    onChange: (next) => {
      const { [key]: _, ...others } = values[component]?.secrets ?? {}
      const secrets = next ? { ...others, [key]: next } : others
      onChange({
        ...values,
        [component]: {
          ...values[component],
          secrets: Object.keys(secrets).length ? secrets : undefined,
        },
      })
    },
  }
}

function componentField(
  { fields, values, checked, onChange, focus }: InputsProps,
  component: string,
  input: TemplateInput,
  { t, locale }: ReturnType<typeof useI18n>,
): FieldProps | undefined {
  const words = inputWords(input, locale)
  const secret = fields.secrets.find((s) => s.component === component && s.input === input.name)
  if (secret) return secretField({ values, checked, onChange }, input, words, secret, focus, t)
  const releases = fields.releases.filter((r) => r.component === component && r.patches[input.name])
  if (!releases.length || releases.some((r) => !isLayer(givenLayer(values, r) ?? r.layer)))
    return undefined
  const { text, fallback, refused, mixed } = fieldOf(releases, values, input)
  if (mixed) return undefined
  const value = text || fallback
  return {
    input,
    words,
    focus: focus === input.name,
    value: text,
    fallback,
    offered: choicesOf(input, value),
    problem: checked ? inputProblem(input, value) : undefined,
    refused: checked && refused ? wordsOf(t, refused) : undefined,
    onChange: (next) =>
      onChange(
        releases.reduce(
          (draft, r) =>
            withLayer(draft, r, setInput(r, givenLayer(draft, r) ?? r.layer, input, next)),
          values,
        ),
      ),
  }
}

type ComponentFieldProps = { field: FieldProps; storage: ProjectStorage | undefined }

function ComponentField({ field, storage }: ComponentFieldProps) {
  const t = useT()
  if (field.input.secret) return <InputField {...field} />
  return (
    <div className="flex flex-col items-stretch gap-1">
      {field.input.name === "storageClass" ? (
        <StorageClassInput field={field} storage={storage} />
      ) : (
        <InputField {...field} />
      )}
      {field.value && field.value !== field.fallback ? (
        <div>
          <Button size="sm" variant="link" onClick={() => field.onChange("")}>
            {t("components.useDefault")}
          </Button>
        </div>
      ) : null}
    </div>
  )
}

function StorageClassInput({ field, storage }: ComponentFieldProps) {
  const held = field.value || field.fallback
  if (field.problem || (held ? !classNamed(storage, held) : !offeredClasses(storage).length))
    return <InputField {...field} />
  return (
    <StorageClassField
      label={<InputLabel label={field.words.label} required={!classNamed(storage, undefined)} />}
      storage={storage}
      value={held || undefined}
      errors={field.refused ? [field.refused] : []}
      onChange={field.onChange}
    />
  )
}

export function OtherInputs({ fields, values, checked, onChange }: InputsProps) {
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

export const isOtherRefused = (fields: Fields, values: Values) =>
  fields.releases.some((r) => editorProblems(fields, r, values).length > 0)

function editorProblems(fields: Fields, release: Schemas.ComponentRelease, values: Values) {
  const inputs = fields.forms[release.component]?.inputs ?? []
  const said = inputs.flatMap((input) => {
    const { text, fallback, refused, mixed } = fieldOf([release], values, input)
    if (mixed) return []
    return refused || inputProblem(input, text || fallback)
      ? pathsOf(release, input.name).map((p) => p.join("."))
      : []
  })
  return release.problems.filter((p) => !isUpgrade(p) && !said.includes(p.at))
}
