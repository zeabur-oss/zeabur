// What a catalog component asks for before Zeabur installs it: the settings that people choose, and
// apart from them the rare ones and the chart's values as YAML.
import { type ComponentProps, lazy, Suspense } from "react"

import type { Schemas } from "@/api/client"
import { FormField } from "@/components/form-field"
import { InputRow, NamespacesField, SwitchRow } from "@/components/input-field"
import { Sheet } from "@/components/section"
import { StorageClassField, useStorage } from "@/components/storage-class"
import { useI18n, useT, type Translate } from "@/i18n"
import {
  type Fields,
  givenLayer,
  givenSecret,
  hasMainFields,
  isRare,
  rowsOf,
  type Values,
} from "@/model/component-plan"
import { isLayer, settingFields, type Layer, valueIn, withValue } from "@/model/component-settings"
import { choicesOf, inputProblem, textOf, valueOf } from "@/model/inputs"
import { classNamed } from "@/model/storage"
import { Skeleton } from "@zeabur-oss/design-system/components/skeleton"
import { Textarea } from "@zeabur-oss/design-system/components/textarea"

const MapInput = lazy(() => import("@/components/map-input").then((m) => ({ default: m.MapInput })))

type InputsProps = {
  fields: Fields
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

const withSecret = (values: Values, secret: Schemas.ComponentSecret, value: string): Values => ({
  ...values,
  [secret.component]: {
    ...values[secret.component],
    secrets: { ...values[secret.component]?.secrets, [secret.key]: value },
  },
})

/** The required keys and the settings of each component. */
export function MainInputs({ fields, values, checked, onChange }: InputsProps) {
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
              rare={false}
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
  const releases = fields.releases.filter((r) => rowsOf(r).some(isRare))
  return (
    <>
      {optional.length > 0 || releases.length > 0 ? (
        <Sheet>
          {releases.map((release) => (
            <ReleaseFields
              key={`${release.component}/${release.release}`}
              release={release}
              rare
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
          errors={checked ? problemsOfTheEditor(release, values) : []}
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
  fields.releases.some((release) => {
    if (problemsOfTheEditor(release, values).length > 0) return true
    const given = givenLayer(values, release) ?? release.layer
    return (
      isLayer(given) &&
      rowsOf(release)
        .filter(isRare)
        .some((input) => fieldOf(release, given, input).problem)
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

/** A row for each input of the release that is `rare` or not, else for each of its `settings` that
 * a form draws, editing its layer. */
function ReleaseFields({
  release,
  rare,
  values,
  checked,
  onChange,
}: Omit<InputsProps, "fields"> & { release: Schemas.ComponentRelease; rare: boolean }) {
  const given = givenLayer(values, release) ?? release.layer
  // A layer that is no map stays the YAML editor's to fix.
  if (!isLayer(given)) return null
  const { catalog } = release
  const set = (paths: string[][], value: unknown) =>
    onChange(
      withLayer(
        values,
        release,
        paths.reduce((layer, path) => withValue(layer, path, value), given),
      ),
    )
  const rows = rowsOf(release)
  if (rows.length === 0)
    return settingFields(release.schema).map((field) => {
      const value = valueIn(given, field.path) ?? valueIn(catalog, field.path)
      const name = field.path.join(".")
      const label = (
        <span className="type-mono" translate="no">
          {name}
        </span>
      )
      return field.kind === "boolean" ? (
        <SwitchRow
          key={name}
          label={label}
          description={field.description}
          checked={value === true}
          onChange={(on) => set([field.path], on)}
        />
      ) : (
        <div key={name} className="px-5 py-4">
          <NamespacesField
            label={label}
            description={field.description}
            names={Array.isArray(value) ? value.filter((n) => typeof n === "string") : []}
            onChange={(names) => set([field.path], names)}
          />
        </div>
      )
    })
  return rows
    .filter((row) => isRare(row) === rare)
    .map((row) => {
      const { input, paths } = row
      const { text, fallback, problem } = fieldOf(release, given, row)
      const Row = input.name === "storageClass" ? StorageClassRow : InputRow
      return (
        <Row
          key={input.name}
          input={input}
          value={text}
          fallback={fallback}
          choices={choicesOf(input, text || fallback)}
          problem={checked ? problem : undefined}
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

/** The problems of the release that no field above the editor says. */
function problemsOfTheEditor(release: Schemas.ComponentRelease, values: Values) {
  const given = givenLayer(values, release) ?? release.layer
  if (!isLayer(given)) return release.problems
  const said = rowsOf(release)
    .filter((input) => fieldOf(release, given, input).problem)
    .flatMap(({ paths }) => paths.map((path) => `${path.join(".")}: `))
  return release.problems.filter((problem) => !said.some((path) => problem.startsWith(path)))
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
