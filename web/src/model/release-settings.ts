// What the running release changed from the one before it, as the rows of Overview name it.
import type { Schemas } from "@/api/client"
import { imageDifference, imageParts } from "@/model/service"

type Release = Schemas.WorkloadRelease

export interface VariableChange {
  name: string
  /** Both, or neither: what a Secret holds is never shown, nor is that it held something else. */
  from?: string
  to?: string
}

export interface Changes {
  /** `same`: the tag stayed and the image behind it did not. */
  image?: { name: string; from?: string; to: string; same: boolean }
  changed: VariableChange[]
  added: VariableChange[]
  removed: VariableChange[]
  /** The other settings. */
  others: Schemas.Message[]
}

/** A value that is read from a Secret or a ConfigMap, as the server writes it. */
const isReference = (value: string) => /^(Secret|ConfigMap) \S+\/\S+$/.test(value)

const lastPart = (repository: string) => repository.split("/").at(-1) ?? repository

function imageChange(before: string, after: string): Changes["image"] {
  const [old, now] = [imageParts(before), imageParts(after)]
  if (old.repository !== now.repository)
    return { name: "", ...imageDifference(before, after), same: false }
  if (old.tag !== undefined && old.tag === now.tag)
    return { name: lastPart(now.repository), to: old.tag, same: true }
  return { name: lastPart(now.repository), ...imageDifference(before, after), same: false }
}

function addVariable(changes: Changes, name: string, from?: string | null, to?: string | null) {
  if (from == null) changes.added.push({ name })
  else if (to == null) changes.removed.push({ name })
  else changes.changed.push(isReference(from) || isReference(to) ? { name } : { name, from, to })
}

/** What the release after `before` changed, read from what `before` has differently. */
export function changesOf(before: Release): Changes {
  const changes: Changes = { changed: [], added: [], removed: [], others: [] }
  for (const { setting, this: from, current: to } of before.differences ?? []) {
    if (setting.key === "release.setting.variable")
      addVariable(changes, setting.params?.name ?? "", from, to)
    else if (setting.key === "release.setting.image" && from && to && !changes.image)
      changes.image = imageChange(from, to)
    else changes.others.push(setting)
  }
  return changes
}
