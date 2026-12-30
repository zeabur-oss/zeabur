// What a person chose for the steps of an install that are not written yet, kept in this browser: the
// cluster holds the settings of a step only once that step is written.
import * as z from "zod/mini"

import { persisted } from "@/lib/stores"
import { type Fields, givenLayer, givenSecret, type Values } from "@/model/component-plan"
import { differences, isLayer, withInputs, withLayer } from "@/model/component-settings"

const layers = z.object({
  releases: z.record(z.string(), z.record(z.string(), z.unknown())),
})

const answers = z.object({
  values: z.record(z.string(), layers),
  /** Whether a masked field was filled in, which the form asks for again. */
  masked: z.boolean(),
  /** The releases with values from outside the form, which it asks for again. */
  other: z.array(z.string()),
})

/** Read anew each time, and one entry for each component, so that two tabs keep each other's. */
const answersOf = (id: string) =>
  persisted(`zeabur.components.answers.${id}`, z.nullable(answers), null)

const releaseName = (r: Fields["releases"][number]) => `${r.component}/${r.release}`

/** Keeps what `draft` sets in the form's own fields. A secret, and a value outside the form that may
 * be one, stay out. Without a draft it forgets the answers. */
export function keepAnswers(id: string, base?: Fields, draft: Values = {}) {
  let values: Values = {}
  const masked = !!base?.secrets.some((s) => givenSecret(draft, s))
  const other: string[] = []
  for (const release of base?.releases ?? []) {
    const given = givenLayer(draft, release)
    if (!base || !isLayer(given) || release.settingsVersion) continue
    const layer = withInputs(base, draft, release, release)
    if (differences(release.layer, layer).length) values = withLayer(values, release, layer)
    if (differences(layer, given).length) other.push(releaseName(release))
  }
  const found = Object.keys(values).length > 0 || masked || other.length > 0
  answersOf(id).set(found ? { values: layersOf(values), masked, other } : null)
}

const layersOf = (values: Values) =>
  Object.fromEntries(
    Object.entries(values).map(([component, { releases }]) => [
      component,
      { releases: releases ?? {} },
    ]),
  )

/** The answers that `plan` has not written yet, and whether some must be typed again. */
export function savedAnswers(id: string, plan: Fields & { done: boolean }) {
  const saved = answersOf(id).get()
  if (!saved || plan.done) return undefined
  const open = plan.releases.filter((r) => !r.settingsVersion)
  const values = open.reduce<Values>((all, release) => {
    const layer = givenLayer(saved.values, release)
    return layer ? withLayer(all, release, layer) : all
  }, {})
  const again =
    (saved.masked && plan.secrets.some((s) => s.state !== "kept")) ||
    open.some((release) => saved.other.includes(releaseName(release)))
  return again || Object.keys(values).length ? { values, again } : undefined
}
