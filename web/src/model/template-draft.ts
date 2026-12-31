import { isMap, isSeq, isScalar } from "yaml"

import { readDocument } from "@/lib/yaml"
import type { Translate } from "@/i18n"
import { operations, applyOperations } from "./template-patch"
import { podTemplatePath } from "./pod-templates"
import { editableFields } from "./template-objects"

type Objects = Record<string, string>
type Doc = ReturnType<typeof readDocument>
export type Target = { label?: string; title: string; keys: string[]; yaml?: boolean }
export type Overrides = Record<string, { base: string; text: string; pins?: string[] }>
export type Rendered = {
  objects: Objects
  patches: Objects
  edits: Objects
  conflicts: string[]
  notes: Record<string, string[]>
  services: Target[]
}

function nameOf(key: string) {
  return key.split("/").at(-1) ?? key
}
function kindOf(key: string) {
  return key.split("/").at(-2)
}
const workloads = new Set([
  "Deployment",
  "StatefulSet",
  "Cluster",
  "Dragonfly",
  "MariaDB",
  "MySQLCluster",
  "PerconaServerMongoDB",
  "Seaweed",
])

/** Only an explicit claim reference establishes ownership. Shared claims stay independent. */
function claimsOf(text: string) {
  const doc = readDocument(text)
  const template = podTemplatePath(doc.get("apiVersion"), doc.get("kind"))
  const volumes = template && doc.getIn([...template, "spec", "volumes"], true)
  if (!isSeq(volumes)) return []
  return volumes.items.flatMap((volume) => {
    if (!isMap(volume)) return []
    const name = volume.getIn(["persistentVolumeClaim", "claimName"])
    return typeof name === "string" ? [name] : []
  })
}

function serviceTargets(objects: Objects): Target[] {
  const keys = Object.keys(objects)
  const services = keys
    .filter((key) => workloads.has(kindOf(key) ?? ""))
    .map((key) => ({ title: nameOf(key), keys: [key] }))
  const owners = new Map<string, Set<Target>>()
  for (const target of services) {
    for (const name of claimsOf(objects[target.keys[0]])) {
      const uses = owners.get(name) ?? new Set()
      uses.add(target)
      owners.set(name, uses)
    }
  }
  for (const key of keys) {
    if (kindOf(key) !== "PersistentVolumeClaim") continue
    const name = nameOf(key)
    const uses = owners.get(name)
    if (uses?.size === 1) for (const service of uses) service.keys.push(key)
    else services.push({ title: name, keys: [key] })
  }
  return services
}

const protectedPaths = [
  ["apiVersion"],
  ["kind"],
  ["metadata", "name"],
  ["metadata", "namespace"],
  ["metadata", "labels", "templates.zeabur.com/template"],
  ["metadata", "labels", "app.kubernetes.io/instance"],
  ["metadata", "annotations", "templates.zeabur.com/inputs"],
  ["metadata", "annotations", "templates.zeabur.com/revision"],
]

export function yamlProblem(base: string, text: string, t: Translate) {
  const doc = readDocument(text)
  if (doc.errors.length) return doc.errors[0].message
  const original = readDocument(base)
  if (protectedPaths.some((path) => original.getIn(path) !== doc.getIn(path)))
    return t("add.identityError")
  try {
    operations(base, text)
  } catch {
    return t("add.patchError")
  }
  return undefined
}

// Descend only into stable, named lists. For reordered or anonymous items require review.
function sameOrder(a: unknown, b: unknown, c: unknown) {
  if (!isSeq(a) || !isSeq(b) || !isSeq(c)) return false
  const names = (seq: typeof a) =>
    seq.items.map((item) => (isMap(item) ? item.get("name") : undefined))
  const keys = names(a)
  if (!keys.every((k) => typeof k === "string") || new Set(keys).size !== keys.length) return false
  return [b, c].every(
    (seq) => seq.items.length === keys.length && names(seq).every((k, i) => k === keys[i]),
  )
}

function mergeKeys(old: unknown, value: unknown, current: unknown) {
  if (isMap(old) && isMap(value) && isMap(current)) {
    const keys = new Set<string>()
    for (const { key } of [...old.items, ...value.items]) {
      if (!isScalar(key) || typeof key.value !== "string") return undefined
      keys.add(key.value)
    }
    return [...keys]
  }
  if (isSeq(old) && sameOrder(old, value, current)) return old.items.map((_, i) => i)
  return undefined
}

function reapply(before: Doc, edited: Doc, next: Doc, path: (string | number)[]): boolean {
  const old = before.getIn(path, true),
    value = edited.getIn(path, true),
    current = next.getIn(path, true)
  const was = JSON.stringify(old),
    now = JSON.stringify(current),
    wanted = JSON.stringify(value)
  if (was === wanted || now === wanted) return true
  const keys = mergeKeys(old, value, current)
  if (keys) return keys.every((key) => reapply(before, edited, next, [...path, key]))
  if (was !== now || !path.length) return false
  if (value === undefined) next.deleteIn(path)
  else next.setIn(path, value)
  return true
}

function rebaseObject(base: string, text: string, original: string | undefined) {
  if (original === undefined) return undefined
  if (original === base) return text
  const next = readDocument(original)
  const edited = readDocument(text)
  if (edited.errors.length) return undefined
  return reapply(readDocument(base), edited, next, []) ? String(next) : undefined
}

export function fieldLabel(t: Translate, field: ReturnType<typeof editableFields>[number]) {
  const k = field.kind
  if (k === "storage") return t("storage.class")
  if (k === "size") return t("add.volumeSize")
  if (k === "nodeSelector" || k === "tolerations") return k
  return t(`form.${k}`)
}

function summary(t: Translate, key: string, base: string, text: string) {
  const old = readDocument(base),
    doc = readDocument(text)
  const title =
    kindOf(key)?.toLowerCase() === nameOf(key) ? (kindOf(key) ?? nameOf(key)) : nameOf(key)
  const notes = editableFields(doc).flatMap((field) => {
    const before = old.getIn(field.path),
      next = doc.getIn(field.path)
    if (before === next || !["number", "string"].includes(typeof next)) return []
    const label = [title, field.prefix?.trim(), fieldLabel(t, field)].filter(Boolean).join(" ")
    return [
      t("add.settingChange", label, String(before ?? t("settings.storeDefault")), String(next)),
    ]
  })
  return notes.length ? notes : [t("add.objectReview", title)]
}

export function renderDraft(objects: Objects, overrides: Overrides, t: Translate): Rendered {
  const edits: Objects = {},
    patches: Objects = {},
    notes: Record<string, string[]> = {},
    conflicts: string[] = []
  for (const [key, { base, text, pins }] of Object.entries(overrides)) {
    const original = objects[key]
    let merged = rebaseObject(base, text, original)
    if (merged === undefined) {
      conflicts.push(key)
      continue
    }
    // Revalidate explicit pins, including their enclosing container names,
    // before accepting a refreshed preview. Never pin a different array item.
    if (pins?.length && base !== original) {
      try {
        const pinned = operations(text, text, pins)
        if (pinned.filter((op) => op.op === "replace").length !== pins.length)
          throw new Error("pin")
        merged = applyOperations(merged, JSON.stringify(pinned)).text
      } catch {
        conflicts.push(key)
        continue
      }
    }
    const patch = operations(original, merged, pins)
    if (!patch.length) continue
    patches[key] = JSON.stringify(patch)
    edits[key] = merged
    notes[key] = summary(t, key, original, merged)
  }
  return {
    objects,
    edits,
    patches,
    notes,
    conflicts,
    services: serviceTargets({ ...objects, ...edits }),
  }
}
