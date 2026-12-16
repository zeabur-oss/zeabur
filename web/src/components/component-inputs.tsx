// The values a catalog component asks for before Zeabur installs it: the person's layer of each
// chart release, and the value of each Secret key.
import { lazy, Suspense } from "react"

import type { Schemas } from "@/api/client"
import { FormField } from "@/components/form-field"
import { BooleanSetting, NamespacesSetting } from "@/components/component-settings"
import { useT, type Translate } from "@/i18n"
import { isLayer, settingFields, valueAt, withValue } from "@/model/component-settings"
import { Skeleton } from "@zeabur-oss/design-system/components/skeleton"
import { Textarea } from "@zeabur-oss/design-system/components/textarea"

const MapInput = lazy(() => import("@/components/map-input").then((m) => ({ default: m.MapInput })))

export type Values = Schemas.ComponentRequestValues

/** What a plan asks for. */
export type Fields = {
  releases: Schemas.ComponentRelease[]
  secrets: Schemas.ComponentSecret[]
}

export const fieldsOf = (plan: Schemas.ComponentPlan): Fields => ({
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

/** A YAML editor for each chart release and a field for each Secret key, grouped by component
 * when more than one asks for values. */
export function InputsForm({
  fields,
  values,
  checked,
  onChange,
}: {
  fields: Fields
  values: Values
  checked: boolean
  onChange: (values: Values) => void
}) {
  const t = useT()
  const components = [...new Set([...fields.releases, ...fields.secrets].map((f) => f.component))]
  return (
    <section className="flex flex-col gap-4">
      <h3 className="type-meta font-medium text-muted-foreground">{t("components.values")}</h3>
      {components.map((component) => (
        <div key={component} className="flex flex-col gap-4">
          {components.length > 1 ? (
            <h4 className="font-medium" translate="no">
              {component}
            </h4>
          ) : null}
          {fields.releases
            .filter((r) => r.component === component)
            .map((release) => (
              <div key={`${release.component}/${release.release}`} className="flex flex-col gap-4">
                <SettingsFields release={release} values={values} onChange={onChange} />
                <FormField
                  label={
                    <span className="font-mono" translate="no">
                      {release.release}
                    </span>
                  }
                  hint={
                    release.inline
                      ? t("components.inputsHint", inputNames(release))
                      : t("components.releaseHint")
                  }
                  errors={checked ? release.problems : []}
                >
                  <Suspense fallback={<Skeleton variant="card" className="h-24 w-full" />}>
                    <MapInput
                      label={release.release}
                      value={givenLayer(values, release) ?? release.layer}
                      onValue={(layer) => onChange(withLayer(values, release, layer))}
                    />
                  </Suspense>
                </FormField>
              </div>
            ))}
          {fields.secrets
            .filter((s) => s.component === component)
            .map((secret) => (
              <FormField
                key={`${secret.component}/${secret.key}`}
                label={
                  <>
                    <span className="font-mono" translate="no">
                      {secret.key}
                    </span>
                    {secret.required ? (
                      <span className="ml-2 type-meta text-muted-foreground">
                        {t("components.required")}
                      </span>
                    ) : null}
                  </>
                }
                hint={hintOf(t, secret)}
                errors={
                  checked && secret.state === "missing" && !givenSecret(values, secret)
                    ? [t("components.needsValue")]
                    : []
                }
              >
                <Textarea
                  rows={3}
                  value={givenSecret(values, secret) ?? ""}
                  autoComplete="off"
                  spellCheck={false}
                  translate="no"
                  onChange={(event) => onChange(withSecret(values, secret, event.target.value))}
                />
              </FormField>
            ))}
        </div>
      ))}
    </section>
  )
}

/** A switch for each boolean and a picker for each list of namespaces in the release's
 * `settings`, editing its layer. */
function SettingsFields({
  release,
  values,
  onChange,
}: {
  release: Schemas.ComponentRelease
  values: Values
  onChange: (values: Values) => void
}) {
  const given = givenLayer(values, release) ?? release.layer
  // A layer that is no map stays the YAML editor's to fix.
  if (!isLayer(given)) return null
  const set = (path: string[], value: unknown) =>
    onChange(withLayer(values, release, withValue(given, path, value)))
  return settingFields(release.schema).map((field) => {
    const value = valueAt(given, release.catalog, field.path)
    return field.kind === "boolean" ? (
      <BooleanSetting
        key={field.path.join(".")}
        field={field}
        checked={value === true}
        onChange={(on) => set(field.path, on)}
      />
    ) : (
      <NamespacesSetting
        key={field.path.join(".")}
        field={field}
        names={Array.isArray(value) ? value.filter((n) => typeof n === "string") : []}
        onChange={(names) => set(field.path, names)}
      />
    )
  })
}

/** The names of an inline release's inputs: the properties of its schema. */
const inputNames = (release: Schemas.ComponentRelease) =>
  Object.keys(release.schema.properties ?? {}).join(", ")

/** The catalog's description, then where the value comes from when the field is empty. */
function hintOf(t: Translate, secret: Schemas.ComponentSecret) {
  const kept = secret.state === "kept"
  const generated = secret.generated && !kept
  return [
    secret.description,
    kept ? t("components.keptSecret") : "",
    generated ? t("components.generatedSecret") : "",
  ]
    .filter(Boolean)
    .join(" ")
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
