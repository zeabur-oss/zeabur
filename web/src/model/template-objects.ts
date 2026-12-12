import { isSeq, parseDocument } from "yaml"

type Path = (string | number)[]
type Field = { path: Path; label: string; number?: boolean; yaml?: boolean }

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
    fields.push({ path: [...path, "storageClassName"], label: prefix + "storageClassName" })
  }
  function resources(path: Path, prefix = "") {
    for (const group of ["requests", "limits"])
      for (const key of ["cpu", "memory"])
        fields.push({ path: [...path, "resources", group, key], label: prefix + group + "." + key })
  }
  function scheduling(path: Path) {
    for (const key of ["nodeSelector", "tolerations"])
      fields.push({ path: [...path, key], label: key, yaml: true })
  }
  if (kind === "PersistentVolumeClaim") storage(spec)
  if (kind === "MariaDB") storage(["spec", "storage"])
  if (kind === "Cluster" && doc.get("apiVersion") === "postgresql.cnpg.io/v1") {
    fields.push({ path: ["spec", "storage", "storageClass"], label: "storageClass" })
    scheduling(["spec", "affinity"])
  }
  if (kind === "Dragonfly") storage(["spec", "snapshot", "persistentVolumeClaimSpec"])
  if (["MariaDB", "Dragonfly", "Cluster"].includes(String(kind))) resources(spec)
  if (["MariaDB", "Dragonfly"].includes(String(kind))) scheduling(spec)
  if (kind === "PerconaServerMongoDB") {
    for (const rs of children(["spec", "replsets"])) {
      const prefix = String(doc.getIn([...rs, "name"])) + " "
      fields.push({ path: [...rs, "size"], label: prefix + "size", number: true })
      resources(rs, prefix)
      storage([...rs, "volumeSpec", "persistentVolumeClaim"], prefix)
      scheduling(rs)
    }
  }
  fields.push(...replicaFields(doc))
  for (const claim of children(["spec", "volumeClaimTemplates"]))
    storage([...claim, "spec"], String(doc.getIn([...claim, "metadata", "name"])) + " ")
  const pod = podSpecPath(kind)
  if (!doc.hasIn([...pod, "containers"])) return fields
  scheduling(pod)
  const containers = [...children([...pod, "containers"]), ...children([...pod, "initContainers"])]
  for (const container of containers)
    resources(container, String(doc.getIn([...container, "name"])) + " ")
  return fields
}

function podSpecPath(kind: unknown): Path {
  if (kind === "Pod") return ["spec"]
  if (kind === "CronJob") return ["spec", "jobTemplate", "spec", "template", "spec"]
  if (kind === "MySQLCluster") return ["spec", "podTemplate", "spec"]
  return ["spec", "template", "spec"]
}

function replicaFields(doc: ReturnType<typeof parseDocument>): Field[] {
  const scalable = ["Deployment", "StatefulSet"].includes(String(doc.get("kind")))
  return ["replicas", "instances"]
    .filter((key) => doc.hasIn(["spec", key]) || (key === "replicas" && scalable))
    .map((key) => ({ path: ["spec", key], label: key, number: true }))
}
