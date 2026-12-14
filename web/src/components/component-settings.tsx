// A switch for each boolean of a release's `settings` and a project picker for each list of
// `format: namespace` strings, writing into the same layer as the values editor.
import { useQuery } from "@tanstack/react-query"
import { useId } from "react"

import type { Schemas } from "@/api/client"
import { projectsQuery } from "@/api/queries"
import { useT } from "@/i18n"
import {
  pick,
  settingFields,
  valueAt,
  withValue,
  type SettingField,
} from "@/model/component-settings"
import { Checkbox } from "@zeabur-oss/design-system/components/checkbox"
import { Label } from "@zeabur-oss/design-system/components/label"
import { Switch } from "@zeabur-oss/design-system/components/switch"

type Layer = Record<string, unknown>

export function SettingsFields({
  release,
  layer,
  onLayer,
}: {
  release: Schemas.ComponentRelease
  layer: Layer
  onLayer: (layer: Layer) => void
}) {
  const fields = settingFields(release.schema)
  if (fields.length === 0) return null
  return (
    <div className="flex flex-col gap-4">
      {fields.map((field) =>
        field.kind === "boolean" ? (
          <BooleanField
            key={field.path.join(".")}
            field={field}
            checked={valueAt(layer, release.catalog, field.path) === true}
            onChange={(on) => onLayer(withValue(layer, field.path, on))}
          />
        ) : (
          <NamespacesField
            key={field.path.join(".")}
            field={field}
            listed={listOf(valueAt(layer, release.catalog, field.path))}
            inUse={release.namespaces ?? []}
            onChange={(names) => onLayer(withValue(layer, field.path, names))}
          />
        ),
      )}
    </div>
  )
}

const listOf = (value: unknown) =>
  Array.isArray(value) ? value.filter((n): n is string => typeof n === "string") : []

function BooleanField({
  field,
  checked,
  onChange,
}: {
  field: SettingField
  checked: boolean
  onChange: (on: boolean) => void
}) {
  const id = useId()
  return (
    <div className="flex items-start gap-2.5">
      <Switch id={id} size="sm" checked={checked} onCheckedChange={onChange} className="mt-0.5" />
      <div className="flex min-w-0 flex-col gap-0.5">
        <Label htmlFor={id} translate="no">
          <span className="type-mono">{field.path.join(".")}</span>
        </Label>
        {field.description ? (
          <p className="text-pretty type-meta text-muted-foreground">{field.description}</p>
        ) : null}
      </div>
    </div>
  )
}

function NamespacesField({
  field,
  listed,
  inUse,
  onChange,
}: {
  field: SettingField
  listed: string[]
  inUse: string[]
  onChange: (names: string[]) => void
}) {
  const t = useT()
  const id = useId()
  const projects = useQuery(projectsQuery)
  const items = projects.data?.items ?? []
  const adopted = new Set(items.filter((p) => p.adopted).map((p) => p.name))
  const names = [...new Set([...adopted, ...inUse, ...listed])].sort(
    (a, b) => Number(adopted.has(b)) - Number(adopted.has(a)) || a.localeCompare(b),
  )
  return (
    <fieldset className="flex min-w-0 flex-col gap-1.5">
      <legend className="mb-1 font-mono text-sm font-medium" translate="no">
        {field.path.join(".")}
      </legend>
      <p className="text-pretty type-meta text-muted-foreground">
        {[field.description, t("components.namespacesHint")].filter(Boolean).join(" ")}
      </p>
      <ul className="max-h-64 divide-y divide-main overflow-y-auto rounded-lg border border-main">
        {names.length === 0 ? (
          <li className="px-3 py-2 text-muted-foreground">{t("components.noProjects")}</li>
        ) : null}
        {names.map((name) => (
          <li key={name} className="flex h-10 min-w-0 items-center gap-2.5 px-3">
            <Checkbox
              id={`${id}-${name}`}
              checked={listed.includes(name)}
              onCheckedChange={(on) => onChange(pick(listed, inUse, name, on === true))}
            />
            <Label htmlFor={`${id}-${name}`} className="min-w-0 flex-1" translate="no">
              <span className="truncate type-mono">{name}</span>
            </Label>
            {inUse.includes(name) ? (
              <span className="type-meta text-muted-foreground">{t("components.inUse")}</span>
            ) : adopted.has(name) ? null : (
              <span className="type-meta text-muted-foreground">{t("components.notProject")}</span>
            )}
          </li>
        ))}
      </ul>
    </fieldset>
  )
}
