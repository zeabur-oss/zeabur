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
  /** What the form asks for again: the names of secrets and of releases with other values. */
  again: z.array(z.string()),
})

/** Read anew each time, and one entry for each component, so that two tabs keep each other's. */
const answersOf = (id: string) =>
  persisted(`zeabur.components.answers.${id}`, z.nullable(answers), null)

const secretName = (s: Fields["secrets"][number]) => `${s.component}/${s.key}`
const releaseName = (r: Fields["releases"][number]) => `${r.component}/${r.release}`

/** Keeps what `draft` sets in the form's own fields. A secret, and a value outside the form that may
 * be one, stay out. Without a draft it forgets the answers. */
export function keepAnswers(id: string, base?: Fields, draft: Values = {}) {
  let values: Values = {}
  const again = (base?.secrets ?? []).filter((s) => givenSecret(draft, s)).map(secretName)
  for (const release of base?.releases ?? []) {
    const given = givenLayer(draft, release)
    if (!base || !isLayer(given) || release.settingsVersion) continue
    const layer = withInputs(base, draft, release, release)
    if (differences(release.layer, layer).length) values = withLayer(values, release, layer)
    if (differences(layer, given).length) again.push(releaseName(release))
  }
  const found = Object.keys(values).length > 0 || again.length > 0
  answersOf(id).set(found ? { values: layersOf(values), again } : null)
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
  const missing = new Set([
    ...open.map(releaseName),
    ...plan.secrets.filter((s) => s.state !== "kept").map(secretName),
  ])
  const again = saved.again.some((name) => missing.has(name))
  return again || Object.keys(values).length ? { values, again } : undefined
}
