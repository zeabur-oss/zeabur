// The values a catalog component asks for before Zeabur installs it: the person's layer of each
// chart release, and the value of each Secret key.
import { lazy, Suspense, useState, type ReactNode } from "react"
import CaretRightIcon from "~icons/ph/caret-right"

import type { Schemas } from "@/api/client"
import { FormField } from "@/components/form-field"
import { InputRow, NamespacesField, SwitchRow } from "@/components/input-field"
import { Sheet } from "@/components/section"
import { useI18n, useT, type Translate } from "@/i18n"
import {
  entersList,
  isLayer,
  settingFields,
  type Layer,
  valueIn,
  withValue,
} from "@/model/component-settings"
import { inputProblem, textOf, valueOf } from "@/model/inputs"
import {
  Collapsible,
  CollapsibleContent,
  CollapsibleTrigger,
} from "@zeabur-oss/design-system/components/collapsible"
import { Skeleton } from "@zeabur-oss/design-system/components/skeleton"
import { Textarea } from "@zeabur-oss/design-system/components/textarea"

const MapInput = lazy(() => import("@/components/map-input").then((m) => ({ default: m.MapInput })))

export type Values = Schemas.ComponentRequestValues

/** What a plan asks for. */
export type Fields = {
  releases: Schemas.ComponentRelease[]
  secrets: Schemas.ComponentSecret[]
}

/** The plan's own arrays: the dialog compares them to tell a new plan. */
export const fieldsOf = (plan: Fields): Fields => ({
  releases: plan.releases,
  secrets: plan.secrets,
})

export const isEmpty = (fields: Fields) =>
  fields.releases.length === 0 && fields.secrets.length === 0

export const isMissing = (fields: Fields) =>
  fields.secrets.some((s) => s.state === "missing") ||
  fields.releases.some((r) => r.problems.length > 0)

const givenLayer = (values: Values, release: Schemas.ComponentRelease) =>
  values[release.component]?.releases?.[release.release]

const givenSecret = (values: Values, secret: Schemas.ComponentSecret) =>
  values[secret.component]?.secrets?.[secret.key]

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

/** The inputs that get a row; the YAML editor has a value inside a list. */
const rowsOf = (release: Schemas.ComponentRelease) =>
  release.inputs.filter(({ paths }) => !paths.some((path) => entersList(release.catalog, path)))

/** Whether a form can show the release as fields, and not only as YAML. */
const hasFields = (release: Schemas.ComponentRelease) =>
  rowsOf(release).length > 0 || settingFields(release.schema).length > 0

/** Something to set before an install without knowing the chart. */
export const isOffered = (fields: Fields) =>
  fields.secrets.some((s) => s.required) || fields.releases.some(hasFields)

/** What the form says first: a key is missing, or the defaults are enough. */
const introOf = (fields: Fields) => {
  if (fields.secrets.some((s) => s.state === "missing")) return "components.fillRequired"
  return isMissing(fields) ? undefined : "components.defaultsWork"
}

/** The settings and required keys of each component, then the optional keys and every other value of
 * its charts as YAML, folded unless they are all there is or hold a problem. */
export function InputsForm({
  fields,
  values,
  checked,
  onChange,
  children,
}: {
  fields: Fields
  values: Values
  checked: boolean
  onChange: (values: Values) => void
  /** More for the folded part. */
  children?: ReactNode
}) {
  const t = useT()
  const offered = isOffered(fields)
  const intro = introOf(fields)
  const required = fields.secrets.filter((s) => s.required)
  const optional = fields.secrets.filter((s) => !s.required)
  const secretRow = (secret: Schemas.ComponentSecret) => (
    <SecretRow
      key={`${secret.component}/${secret.key}`}
      secret={secret}
      value={givenSecret(values, secret) ?? ""}
      checked={checked}
      onChange={(value) => onChange(withSecret(values, secret, value))}
    />
  )
  const refused = checked && fields.releases.some((r) => problemsOfTheEditor(r, values).length > 0)
  const [open, setOpen] = useState(!offered)
  const components = [
    ...new Set([...fields.releases.filter(hasFields), ...required].map((f) => f.component)),
  ]
  const named = components.length > 1
  return (
    <div className="flex flex-col gap-5">
      {offered && intro ? <p className="type-body text-pretty text-secondary">{t(intro)}</p> : null}
      {components.map((component) => {
        const releases = fields.releases.filter((r) => r.component === component && hasFields(r))
        return (
          <section key={component} className="flex flex-col gap-2">
            {named ? (
              <h3 className="font-medium" translate="no">
                {component}
              </h3>
            ) : null}
            <Sheet>
              {required.filter((s) => s.component === component).map(secretRow)}
              {releases.map((release) => (
                <ReleaseFields
                  key={release.release}
                  release={release}
                  values={values}
                  checked={checked}
                  onChange={onChange}
                />
              ))}
            </Sheet>
          </section>
        )
      })}
      <Collapsible open={open || refused} onOpenChange={setOpen}>
        <CollapsibleTrigger variant="disclosure">
          <CaretRightIcon aria-hidden="true" />
          {t("components.advanced")}
        </CollapsibleTrigger>
        <CollapsibleContent>
          <div className="flex flex-col gap-5 pt-3">
            {optional.length > 0 ? <Sheet>{optional.map(secretRow)}</Sheet> : null}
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
            {children}
          </div>
        </CollapsibleContent>
      </Collapsible>
    </div>
  )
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

/** A row for each input of the release, else for each of its `settings` that a form draws,
 * editing its layer. */
function ReleaseFields({
  release,
  values,
  checked,
  onChange,
}: {
  release: Schemas.ComponentRelease
  values: Values
  checked: boolean
  onChange: (values: Values) => void
}) {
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
  return rows.map((releaseInput) => {
    const { input, paths } = releaseInput
    const { text, fallback, problem } = fieldOf(release, given, releaseInput)
    return (
      <InputRow
        key={input.name}
        input={input}
        value={text}
        fallback={fallback}
        problem={checked ? problem : undefined}
        onChange={(next) => set(paths, next === "" ? undefined : valueOf(input.schema, next))}
      />
    )
  })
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

/** Where each Secret key's value comes from. The steps show each release's layer. */
export function InputsReview({ secrets }: { secrets: Schemas.ComponentSecret[] }) {
  const t = useT()
  if (secrets.length === 0) return null
  return (
    <section className="flex flex-col gap-2">
      <h3 className="type-meta font-medium text-muted-foreground">{t("components.values")}</h3>
      <dl className="flex flex-col gap-1 text-sm">
        {secrets.map((secret) => (
          <div key={`${secret.component}/${secret.key}`} className="flex flex-wrap gap-x-4">
            <dt className="font-mono break-all text-muted-foreground" translate="no">
              {secret.key}
            </dt>
            <dd className="min-w-0 break-all whitespace-pre-wrap">{reviewOf(t, secret)}</dd>
          </div>
        ))}
      </dl>
    </section>
  )
}

const reviews: Record<Schemas.InputState, (t: Translate) => string> = {
  given: (t) => t("components.value.set"),
  kept: (t) => t("components.value.kept"),
  generated: (t) => t("components.value.generated"),
  empty: (t) => t("components.value.empty"),
  missing: (t) => t("components.value.empty"),
}

const reviewOf = (t: Translate, secret: Schemas.ComponentSecret) => reviews[secret.state](t)
