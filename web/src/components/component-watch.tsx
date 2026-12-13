// The namespaces a chart's controller watches: a choice above the release's values, and what the
// plan writes.
import { useId } from "react"

import type { Schemas } from "@/api/client"
import { useT } from "@/i18n"
import { choicesOf, watchOf, withWatch } from "@/model/component-watch"
import { Alert, AlertDescription } from "@zeabur-oss/design-system/components/alert"
import { Checkbox } from "@zeabur-oss/design-system/components/checkbox"
import { Label } from "@zeabur-oss/design-system/components/label"
import { RadioGroup, RadioOption } from "@zeabur-oss/design-system/components/radio"

type Layer = Record<string, unknown>

/** Every namespace, or the projects and namespaces picked; writes the choice into `layer`. */
export function WatchPicker({
  watch,
  layer,
  onLayer,
}: {
  watch: Schemas.ReleaseWatch
  layer: Layer
  onLayer: (layer: Layer) => void
}) {
  const t = useT()
  const id = useId()
  const { all, names } = watchOf(layer, watch)
  const { projects, others } = choicesOf(watch, names)
  const pick = (name: string, on: boolean) =>
    onLayer(withWatch(layer, watch, false, on ? [...names, name] : names.filter((n) => n !== name)))
  const box = (name: string, hint?: string) => (
    <li key={name} className="flex h-10 min-w-0 items-center gap-2.5 px-3">
      <Checkbox
        id={`${id}-${name}`}
        checked={names.includes(name)}
        onCheckedChange={(checked) => pick(name, checked)}
      />
      <Label htmlFor={`${id}-${name}`} className="min-w-0 flex-1" translate="no">
        <span className="truncate type-mono">{name}</span>
      </Label>
      {hint ? <span className="type-meta text-muted-foreground">{hint}</span> : null}
    </li>
  )
  return (
    <fieldset className="flex min-w-0 flex-col gap-2">
      <legend className="mb-1.5 text-sm font-medium">{t("components.watch.legend")}</legend>
      <p className="text-pretty text-muted-foreground">{watch.summary}</p>
      {watch.allAt ? (
        <RadioGroup
          value={all ? "all" : "some"}
          onValueChange={(value) => onLayer(withWatch(layer, watch, value === "all", names))}
        >
          <RadioOption value="some" label={t("components.watch.some")} />
          <RadioOption
            value="all"
            label={t("components.watch.all")}
            description={t("components.watch.allHint")}
          />
        </RadioGroup>
      ) : null}
      {all ? null : (
        <ul
          aria-label={t("components.watch.some")}
          className="max-h-64 divide-y divide-main overflow-y-auto rounded-lg border border-main"
        >
          {projects.length + others.length === 0 ? (
            <li className="px-3 py-2 text-muted-foreground">{t("components.watch.noProjects")}</li>
          ) : null}
          {projects.map((name) =>
            box(name, watch.needed.includes(name) ? t("components.watch.inUse") : undefined),
          )}
          {others.map((name) =>
            box(
              name,
              watch.needed.includes(name)
                ? t("components.watch.inUse")
                : t("components.watch.notProject"),
            ),
          )}
        </ul>
      )}
    </fieldset>
  )
}

/** What the plan's layer watches, and the namespaces it leaves out because they are gone. */
export function WatchReview({ releases }: { releases: Schemas.ComponentRelease[] }) {
  const t = useT()
  return releases.flatMap(({ component, release, watch }) =>
    watch ? (
      <Alert key={`${component}/${release}`} variant="info" role="note">
        <AlertDescription>
          {watch.all
            ? t("components.watch.reviewAll", component)
            : watch.namespaces.length > 0
              ? t("components.watch.reviewSome", component, watch.namespaces.join(", "))
              : t("components.watch.reviewNone", component)}
          {watch.gone.length > 0 ? ` ${t("components.watch.gone", watch.gone.join(", "))}` : null}
        </AlertDescription>
      </Alert>
    ) : (
      []
    ),
  )
}
