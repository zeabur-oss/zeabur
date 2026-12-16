import { useQuery } from "@tanstack/react-query"
import { useId } from "react"

import { projectsQuery } from "@/api/queries"
import { useT } from "@/i18n"
import type { NamespaceSetting } from "@/model/namespace-settings"
import { Checkbox } from "@zeabur-oss/design-system/components/checkbox"
import { Label } from "@zeabur-oss/design-system/components/label"

/** A checkbox for each namespace, for a release setting that lists namespaces. */
export function NamespacePicker({
  setting,
  names,
  onChange,
}: {
  setting: NamespaceSetting
  names: string[]
  onChange: (names: string[]) => void
}) {
  const t = useT()
  const id = useId()
  const projects = useQuery(projectsQuery)
  const known = projects.data?.items.map((p) => p.name) ?? []
  const shown = [...known, ...names.filter((n) => !known.includes(n))]
  const toggle = (name: string, on: boolean) =>
    onChange(on ? [...names, name].sort() : names.filter((n) => n !== name))
  return (
    <fieldset className="flex min-w-0 flex-col gap-1.5">
      <legend className="mb-1 font-mono text-sm font-medium" translate="no">
        {setting.path.join(".")}
      </legend>
      {setting.description ? (
        <p className="text-pretty type-meta text-muted-foreground">{setting.description}</p>
      ) : null}
      <ul className="max-h-64 divide-y divide-main overflow-y-auto rounded-lg border border-main">
        {shown.length === 0 ? (
          <li className="px-3 py-2 text-muted-foreground">{t("components.noNamespaces")}</li>
        ) : null}
        {shown.map((name) => (
          <li key={name} className="flex h-10 min-w-0 items-center gap-2.5 px-3">
            <Checkbox
              id={`${id}-${name}`}
              checked={names.includes(name)}
              onCheckedChange={(on) => toggle(name, on === true)}
            />
            <Label htmlFor={`${id}-${name}`} className="min-w-0 flex-1" translate="no">
              <span className="truncate type-mono">{name}</span>
            </Label>
          </li>
        ))}
      </ul>
    </fieldset>
  )
}
