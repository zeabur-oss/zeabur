import { strToU8, zipSync } from "fflate"
import { stringify } from "yaml"
import type { Rendered } from "./template-draft"

const descriptor = { apiVersion: "kustomize.config.k8s.io/v1beta1", kind: "Kustomization" }
function literal(value: string) {
  return value.replace(/[.*+?^$\x7b\x7d()|[\]\\]/g, "\\$&")
}

/** Resource names never become file paths. Emit local resources and JSON patches only. */
export function archive(draft: Rendered) {
  const files: Record<string, Uint8Array> = {}
  const resources: string[] = []
  const patches = []
  if (draft.conflicts.length) throw new Error("conflict")
  for (const [key, text] of Object.entries(draft.objects)) {
    const parts = key.split("/")
    const [version, kind, name] = parts.slice(-3)
    if (kind === "Secret") throw new Error("Secret")
    const group = parts.length === 4 ? parts[0] : ""
    const id = resources.length + 1
    const file = "object-" + id + ".yaml"
    files["base/" + file] = strToU8(text)
    resources.push(file)
    const patch = draft.patches[key]
    if (!patch) continue
    const path = "patch-" + id + ".json"
    files["overlay/" + path] = strToU8(JSON.stringify(JSON.parse(patch), null, 2) + "\n")
    patches.push({
      target: {
        group: group ? literal(group) : "^$",
        version: literal(version),
        kind: literal(kind),
        name: literal(name),
      },
      path,
    })
  }
  files["base/kustomization.yaml"] = strToU8(stringify({ ...descriptor, resources }))
  files["overlay/kustomization.yaml"] = strToU8(
    stringify({ ...descriptor, resources: ["../base"], patches }),
  )
  return zipSync(files)
}
export function downloadOverlay(draft: Rendered) {
  const href = URL.createObjectURL(
    new Blob([new Uint8Array(archive(draft))], { type: "application/zip" }),
  )
  const a = document.createElement("a")
  a.href = href
  a.download = "kustomize.zip"
  a.click()
  setTimeout(() => URL.revokeObjectURL(href), 30000)
}
