// What a catalog component asks for before Zeabur installs it: the settings that people choose, and
// apart from them the rare ones and the chart's values as YAML.
import { type ComponentProps, lazy, Suspense } from "react"

import type { Schemas } from "@/api/client"
import { FormField } from "@/components/form-field"
import { InputRow } from "@/components/input-field"
import { Sheet } from "@/components/section"
import { StorageClassField, useStorage } from "@/components/storage-class"
import { useI18n, useT, type Translate, writeSentence } from "@/i18n"
import {
  type Fields,
  givenLayer,
  givenSecret,
  hasMainFields,
  mainRows,
  otherRows,
  type Values,
} from "@/model/component-plan"
import { differences, isLayer, type Layer, valueIn, withValue } from "@/model/component-settings"
import { choicesOf, inputProblem, textOf, valueOf } from "@/model/inputs"
import { classNamed } from "@/model/storage"
import { Skeleton } from "@zeabur-oss/design-system/components/skeleton"
import { Textarea } from "@zeabur-oss/design-system/components/textarea"

const MapInput = lazy(() => import("@/components/map-input").then((m) => ({ default: m.MapInput })))

type InputsProps = {
  fields: Fields
  focus?: string
  values: Values
  /** Say what is wrong at each field. */
  checked: boolean
  onChange: (values: Values) => void
}

const withLayer = (values: Values, release: Schemas.ComponentRelease, layer: unknown): Values => ({
  ...values,
  [release.component]: {
    ...values[release.component],
    // A text that is no map goes as it is, for the server to refuse.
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

export function suggestedDraft(
  plan: Fields | undefined,
  component: string,
  name: string | undefined,
  value: number | undefined,
): Values {
  if (!plan || !name || value === undefined) return {}
  for (const release of plan.releases) {
    if (release.component !== component) continue
    const row = mainRows(release).find(({ input }) => input.name === name)
    if (!row || row.input.schema.type !== "integer" || inputProblem(row.input, String(value)))
      continue
    if (row.paths.some((path) => valueIn(release.layer, path) !== undefined)) return {}
    const { fallback } = fieldOf(release, release.layer, row)
    if (Number(fallback || row.input.schema.default) >= value) return {}
    const layer = row.paths.reduce((next, path) => withValue(next, path, value), release.layer)
    return withLayer({}, release, layer)
  }
  return {}
}

const withSecret = (values: Values, secret: Schemas.ComponentSecret, value: string): Values => ({
  ...values,
  [secret.component]: {
    ...values[secret.component],
    secrets: { ...values[secret.component]?.secrets, [secret.key]: value },
  },
})

/** The required keys and the settings of each component. */
export function MainInputs({ fields, values, checked, onChange, focus }: InputsProps) {
  const required = fields.secrets.filter((s) => s.required)
  const releases = fields.releases.filter(hasMainFields)
  const components = [...new Set([...releases, ...required].map((f) => f.component))]
  return components.map((component) => (
    <section key={component} className="flex flex-col gap-2">
      {components.length > 1 ? (
        <h3 className="type-body font-medium text-main" translate="no">
          {component}
        </h3>
      ) : null}
      <Sheet>
        <SecretRows
          secrets={required.filter((s) => s.component === component)}
          values={values}
          checked={checked}
          onChange={onChange}
        />
        {releases
          .filter((r) => r.component === component)
          .map((release) => (
            <ReleaseFields
              key={release.release}
              release={release}
              rows={mainRows(release)}
              focus={focus}
              values={values}
              checked={checked}
              onChange={onChange}
            />
          ))}
      </Sheet>
    </section>
  ))
}

/** The rare settings, the optional keys, and every other value of the charts as YAML. */
export function OtherInputs({ fields, values, checked, onChange }: InputsProps) {
  const t = useT()
  const optional = fields.secrets.filter((s) => !s.required)
  const releases = fields.releases.filter((r) => otherRows(r).length > 0)
  return (
    <>
      {optional.length > 0 || releases.length > 0 ? (
        <Sheet>
          {releases.map((release) => (
            <ReleaseFields
              key={`${release.component}/${release.release}`}
              release={release}
              rows={otherRows(release)}
              values={values}
              checked={checked}
              onChange={onChange}
            />
          ))}
          <SecretRows secrets={optional} values={values} checked={checked} onChange={onChange} />
        </Sheet>
      ) : null}
      {fields.releases.map((release) => (
        <FormField
          key={`${release.component}/${release.release}`}
          label={
            fields.releases.length > 1
              ? `${t("components.yaml")}${t("common.sep")}${release.release}`
              : t("components.yaml")
          }
          hint={
            release.inline
              ? t("components.inputsHint", inputNames(release))
              : t("components.releaseHint")
          }
          errors={
            checked
              ? problemsOfTheEditor(release, values).map((problem) => wordsOf(t, problem))
              : []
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
      ))}
    </>
  )
}

/** Whether the server refuses something that no field of `MainInputs` says. */
export const isOtherRefused = (fields: Fields, values: Values) =>
  isFieldRefused(fields, values) ||
  fields.releases.some((release) => problemsOfTheEditor(release, values).length > 0)

/** Whether a field of `OtherInputs` holds a value that its schema refuses. */
export const isFieldRefused = (fields: Fields, values: Values) =>
  fields.releases.some((release) => {
    const given = givenLayer(values, release) ?? release.layer
    return (
      isLayer(given) && otherRows(release).some((input) => fieldOf(release, given, input).problem)
    )
  })

function SecretRows({
  secrets,
  values,
  checked,
  onChange,
}: Omit<InputsProps, "fields"> & { secrets: Schemas.ComponentSecret[] }) {
  return secrets.map((secret) => (
    <SecretRow
      key={`${secret.component}/${secret.key}`}
      secret={secret}
      value={givenSecret(values, secret) ?? ""}
      checked={checked}
      onChange={(value) => onChange(withSecret(values, secret, value))}
    />
  ))
}

function SecretRow({
  secret,
  value,
  checked,
  onChange,
}: {
  secret: Schemas.ComponentSecret
  value: string
  checked: boolean
  onChange: (value: string) => void
}) {
  const t = useT()
  const { locale } = useI18n()
  const words = secretWords(secret, locale)
  return (
    <div className="px-5 py-4">
      <FormField
        label={
          <>
            {words.label ?? (
              <span className="font-mono" translate="no">
                {secret.key.split("/").at(-1)}
              </span>
            )}
            {secret.required ? (
              <span className="ml-2 type-meta text-muted-foreground">
                {t("components.required")}
              </span>
            ) : null}
          </>
        }
        hint={hintOf(t, secret, words.description)}
        errors={checked && secret.state === "missing" && !value ? [t("components.needsValue")] : []}
      >
        <Textarea
          rows={3}
          value={value}
          autoComplete="off"
          spellCheck={false}
          translate="no"
          onChange={(event) => onChange(event.target.value)}
        />
      </FormField>
    </div>
  )
}

/** A field for each of `rows`, editing the layer of the release. */
function ReleaseFields({
  focus,
  release,
  rows,
  values,
  checked,
  onChange,
}: Omit<InputsProps, "fields"> & {
  release: Schemas.ComponentRelease
  rows: Schemas.ReleaseInput[]
}) {
  const t = useT()
  const given = givenLayer(values, release) ?? release.layer
  // A layer that is no map stays the YAML editor's to fix.
  if (!isLayer(given)) return null
  const set = (paths: string[][], value: unknown) =>
    onChange(
      withLayer(
        values,
        release,
        paths.reduce((layer, path) => withValue(layer, path, value), given),
      ),
    )
  return rows.map((row) => {
    const { input, paths } = row
    const { text, fallback, problem } = fieldOf(release, given, row)
    const refused = refusedAt(release, given, row)
    const Row = input.name === "storageClass" ? StorageClassRow : InputRow
    return (
      <Row
        key={input.name}
        focus={focus === input.name}
        input={input}
        value={text}
        fallback={fallback}
        choices={choicesOf(input, text || fallback)}
        problem={checked ? problem : undefined}
        refused={checked && refused ? wordsOf(t, refused) : undefined}
        onChange={(next) => set(paths, next === "" ? undefined : valueOf(input.schema, next))}
      />
    )
  })
}

/** The kinds of disk of the cluster. A class that the cluster does not list keeps a text field. */
function StorageClassRow(props: ComponentProps<typeof InputRow>) {
  // Every project reads the same classes, and every cluster has this namespace.
  const storage = useStorage("kube-system")
  const held = props.value || props.fallback
  if (!classNamed(storage, held)) return <InputRow {...props} />
  return (
    <div className="px-5 py-4">
      <StorageClassField storage={storage} value={held || undefined} onChange={props.onChange} />
    </div>
  )
}

/** The person's value of an input as text, the value that holds without it, and what is wrong. An
 * input with several places shows the first that has a value.
 * The values of a chart release hold each default; an inline release has no values of its own. */
function fieldOf(
  release: Schemas.ComponentRelease,
  given: Layer,
  { input, paths }: Schemas.ReleaseInput,
) {
  const first = (values: Layer) => paths.map((path) => valueIn(values, path)).find((v) => v != null)
  const text = textOf(first(given))
  const held = release.inline ? input.schema.default : first(release.catalog)
  const fallback = textOf(held)
  return { text, fallback, problem: inputProblem(input, text || fallback) }
}

/** What the server refuses, in the reader's language where it has a sentence for it. */
const wordsOf = (t: Translate, { summary, detail }: Schemas.ReleaseProblem) =>
  (summary && writeSentence(t, summary)) ?? detail

/** What only the server could refuse at a field, until the field has another value. */
const refusedAt = (
  release: Schemas.ComponentRelease,
  given: Layer,
  { paths }: Schemas.ReleaseInput,
) =>
  release.problems.find(
    ({ at, summary }) =>
      summary &&
      paths.some(
        (path) =>
          path.join(".") === at &&
          textOf(valueIn(given, path)) === textOf(valueIn(release.layer, path)),
      ),
  )

/** The problems of the release that no field above the editor says. */
function problemsOfTheEditor(release: Schemas.ComponentRelease, values: Values) {
  const given = givenLayer(values, release) ?? release.layer
  if (!isLayer(given)) return release.problems
  const said = [...mainRows(release), ...otherRows(release)]
    .filter((input) => fieldOf(release, given, input).problem || refusedAt(release, given, input))
    .flatMap(({ paths }) => paths.map((path) => path.join(".")))
  return release.problems.filter(({ at }) => !said.includes(at))
}

/** The names of an inline release's inputs: the properties of its schema. */
const inputNames = (release: Schemas.ComponentRelease) =>
  Object.keys(release.schema.properties ?? {}).join(", ")

/** The label and description in `locale`, else in English. A catalog before v0.7.20 has no label. */
function secretWords(secret: Schemas.ComponentSecret, locale: string) {
  const local = secret.locales?.[locale]
  return {
    label: local?.label ?? secret.label,
    description: local?.description ?? secret.description,
  }
}

/** The description, then where the value comes from when the field is empty. */
function hintOf(t: Translate, secret: Schemas.ComponentSecret, description: string) {
  const kept = secret.state === "kept"
  const generated = secret.generated && !kept
  const parts = [
    description,
    kept ? t("components.keptSecret") : "",
    generated ? t("components.generatedSecret") : "",
  ]
  return t("common.sentences", parts)
}
