import { isSeq, parseDocument } from "yaml"

import { podTemplatePath } from "@/model/pod-templates"

type Path = (string | number)[]
type Field = {
  path: Path
  prefix?: string
  kind:
    | "storage"
    | "size"
    | "replicas"
    | "cpuRequest"
    | "memoryRequest"
    | "cpuLimit"
    | "memoryLimit"
    | "nodeSelector"
    | "tolerations"
}

export function editableFields(doc: ReturnType<typeof parseDocument>): Field[] {
  if (doc.errors.length) return []
  const kind = doc.get("kind")
  const fields: Field[] = []
  const spec = ["spec"]
  const children = (path: Path) => {
    const list = doc.getIn(path, true)
    return isSeq(list) ? list.items.map((_, i) => [...path, i]) : []
  }
  function storage(path: Path, prefix = "") {
    fields.push({ path: [...path, "storageClassName"], kind: "storage", prefix })
    const size = [
      ...path,
      ...(kind === "MariaDB" ? ["size"] : ["resources", "requests", "storage"]),
    ]
    if (doc.hasIn(size)) fields.push({ path: size, kind: "size", prefix })
  }
  function resources(path: Path, prefix = "") {
    for (const [group, suffix] of [
      ["requests", "Request"],
      ["limits", "Limit"],
    ] as const)
      for (const key of ["cpu", "memory"] as const)
        fields.push({ path: [...path, "resources", group, key], prefix, kind: `${key}${suffix}` })
  }
  function scheduling(path: Path) {
    for (const key of ["nodeSelector", "tolerations"] as const)
      fields.push({ path: [...path, key], kind: key })
  }
  if (kind === "PersistentVolumeClaim") storage(spec)
  if (kind === "MariaDB") storage(["spec", "storage"])
  if (kind === "Cluster" && doc.get("apiVersion") === "postgresql.cnpg.io/v1") {
    fields.push({ path: ["spec", "storage", "storageClass"], kind: "storage" })
    scheduling(["spec", "affinity"])
  }
  if (kind === "Dragonfly") storage(["spec", "snapshot", "persistentVolumeClaimSpec"])
  if (["MariaDB", "Dragonfly", "Cluster"].includes(String(kind))) resources(spec)
  if (["MariaDB", "Dragonfly"].includes(String(kind))) scheduling(spec)
  if (kind === "PerconaServerMongoDB") {
    for (const rs of children(["spec", "replsets"])) {
      const prefix = String(doc.getIn([...rs, "name"])) + " "
      fields.push({ path: [...rs, "size"], kind: "replicas", prefix })
      resources(rs, prefix)
      storage([...rs, "volumeSpec", "persistentVolumeClaim"], prefix)
      scheduling(rs)
    }
  }
  fields.push(...replicaFields(doc))
  for (const claim of children(["spec", "volumeClaimTemplates"]))
    storage([...claim, "spec"], String(doc.getIn([...claim, "metadata", "name"])) + " ")
  const pod = podSpecPath(doc.get("apiVersion"), kind)
  if (!pod || !doc.hasIn([...pod, "containers"])) return fields
  scheduling(pod)
  const containers = [...children([...pod, "containers"]), ...children([...pod, "initContainers"])]
  for (const container of containers)
    resources(container, String(doc.getIn([...container, "name"])) + " ")
  return fields
}

function podSpecPath(apiVersion: unknown, kind: unknown): Path | undefined {
  if (kind === "Pod") return ["spec"]
  if (kind === "MySQLCluster") return ["spec", "podTemplate", "spec"]
  const template = podTemplatePath(apiVersion, kind)
  return template && [...template, "spec"]
}

function replicaFields(doc: ReturnType<typeof parseDocument>): Field[] {
  const scalable = ["Deployment", "StatefulSet"].includes(String(doc.get("kind")))
  return ["replicas", "instances"]
    .filter((key) => doc.hasIn(["spec", key]) || (key === "replicas" && scalable))
    .map((key) => ({ path: ["spec", key], kind: "replicas" as const }))
}
