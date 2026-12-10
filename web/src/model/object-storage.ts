// Object storage the SeaweedFS Operator runs: a `Seaweed` with an S3 gateway, its `Bucket`s, one
// IAM user (`S3Identity`, `S3Credentials`, `S3Policy`, `S3PolicyBinding`) that services use, and
// more users whose policy reaches only some buckets.
// https://github.com/seaweedfs/seaweedfs-operator/tree/seaweedfs-operator-0.1.43/api/v1
import type { Schemas } from "@/api/client"
import { rules } from "@/api/rules"
import type { Connectable } from "@/model/connect"
import { fits } from "@/model/rules"
import type { Event } from "@/model/service"
import { parseQuantity } from "@/lib/amount"
import type { AppTemplate } from "@/model/app-templates"

export type ObjectStorage = Schemas.SeaweedObjectStorage
export type Bucket = Schemas.SeaweedBucket
export type AccessKey = Schemas.SeaweedAccessKey
type Statement = Schemas.SeaweedPolicyStatement
type Change = Schemas.Change

const API_VERSION = "seaweed.seaweedfs.com/v1"
const GROUP = "seaweed.seaweedfs.com"
const IMAGE = "chrislusf/seaweedfs:4.48"
const PORT = 8333

const PLURAL: Record<string, string> = {
  Seaweed: "seaweeds",
  Bucket: "buckets",
  S3Identity: "s3identities",
  S3Credentials: "s3credentials",
  S3Policy: "s3policies",
  S3PolicyBinding: "s3policybindings",
}

export interface NewObjectStorage {
  name: string
  /** The volume server's disk. */
  storage: string
  storageClass?: string
  /** S3 bucket names. */
  buckets: string[]
}

/** A new store, with the disk of Zeabur Catalog's `seaweedfs` template; none without it. */
export const newObjectStorage = (templates: readonly AppTemplate[] = []): NewObjectStorage => {
  const input = templates
    .find((t) => t.id === "seaweedfs")
    ?.inputs.find((i) => i.name === "storage")
  const storage = input?.schema.default
  return { name: "files", storage: storage == null ? "" : String(storage), buckets: [] }
}

/** The IAM user Zeabur makes for services, and the name of each of its objects. */
const userOf = (store: string) => `${store}-app`

const restrictedPod = {
  runAsNonRoot: true,
  runAsUser: 1000,
  runAsGroup: 1000,
  fsGroup: 1000,
  seccompProfile: { type: "RuntimeDefault" },
}
const restricted = {
  allowPrivilegeEscalation: false,
  capabilities: { drop: ["ALL"] },
}
const secured = {
  podSecurityContext: restrictedPod,
  containerSecurityContext: restricted,
}

/** What each SeaweedFS server asks for, sized for a small node. The operator copies these to the
 * container and keeps `storage` for the volume server's claim. */
const sized = {
  requests: { cpu: "50m", memory: "128Mi" },
  limits: { memory: "512Mi" },
}

/** SeaweedFS writes each bucket to volumes of its own and makes 7 at a time, each up to
 * `volumeSizeLimitMB` (30000 by default and at most). Without a count, a volume server takes as
 * many volumes as fit in the free space of the node's disk, not of its claim: a small store gets
 * one volume and cannot store a bucket.
 * https://github.com/seaweedfs/seaweedfs/blob/4.48/weed/topology/volume_growth.go
 * https://github.com/seaweedfs/seaweedfs/blob/4.48/weed/storage/store.go */
const VOLUMES = 100
const MAX_VOLUME_MB = 30_000

/** The size of each volume and the number of volumes, so that they fill the disk. */
function volumeLimits(storage: string) {
  const bytes = parseQuantity(storage)
  if (!bytes) return { master: {}, volume: {} }
  const mib = Math.floor(bytes / 2 ** 20)
  const volumeSizeLimitMB = Math.max(1, Math.min(MAX_VOLUME_MB, Math.floor(mib / VOLUMES)))
  const maxVolumeCounts = Math.max(1, Math.floor(mib / volumeSizeLimitMB))
  return { master: { volumeSizeLimitMB }, volume: { maxVolumeCounts } }
}

const create = (object: Record<string, unknown>): Change => ({
  op: "create",
  object: { ...object },
})

const persisted = (storageClass?: string) => ({
  enabled: true,
  resources: { requests: { storage: "1Gi" } },
  ...(storageClass ? { storageClassName: storageClass } : {}),
})

const bucketObject = (store: string, bucket: string) => ({
  apiVersion: API_VERSION,
  kind: "Bucket",
  metadata: { name: `${store}-${bucket}` },
  spec: {
    name: bucket,
    seaweedRef: { name: store },
    reclaimPolicy: "Delete",
    access: [{ user: userOf(store), actions: ["Read", "Write", "List", "Tagging"] }],
  },
})

/** The objects of a new store: the `Seaweed`, its IAM user with full access, and its buckets. */
export function createObjectStorage(form: NewObjectStorage): Change[] {
  const { name, storage, storageClass } = form
  const user = userOf(name)
  const ref = { seaweedRef: { name } }
  const limits = volumeLimits(storage)
  return [
    create({
      apiVersion: API_VERSION,
      kind: "Seaweed",
      metadata: { name },
      spec: {
        image: IMAGE,
        volumeServerDiskCount: 1,
        master: {
          replicas: 1,
          persistence: persisted(storageClass),
          ...limits.master,
          ...sized,
          ...secured,
        },
        volume: {
          replicas: 1,
          ...sized,
          requests: { ...sized.requests, storage },
          ...limits.volume,
          ...(storageClass ? { storageClassName: storageClass } : {}),
          ...secured,
        },
        filer: {
          replicas: 1,
          persistence: persisted(storageClass),
          ...sized,
          ...secured,
        },
        s3: { replicas: 1, port: PORT, ...sized, ...secured },
      },
    }),
    create({
      apiVersion: API_VERSION,
      kind: "S3Identity",
      metadata: { name: user },
      spec: ref,
    }),
    create({
      apiVersion: API_VERSION,
      kind: "S3Credentials",
      metadata: { name: user },
      spec: { ...ref, identityRef: { name: user } },
    }),
    create({
      apiVersion: API_VERSION,
      kind: "S3Policy",
      metadata: { name: user },
      spec: {
        ...ref,
        statements: [{ effect: "Allow", actions: ["s3:*"], resources: ["*"] }],
      },
    }),
    create({
      apiVersion: API_VERSION,
      kind: "S3PolicyBinding",
      metadata: { name: user },
      spec: {
        ...ref,
        policyRef: { name: user },
        subjects: [{ kind: "S3Identity", name: user }],
      },
    }),
    ...form.buckets.map((b) => create(bucketObject(name, b))),
  ]
}

export const createBucket = (store: string, bucket: string): Change[] => [
  create(bucketObject(store, bucket)),
]

const remove = (kind: string, name: string): Change => ({
  op: "delete",
  resource: { group: GROUP, version: "v1", resource: PLURAL[kind] ?? "" },
  name,
})

export const deleteBucket = (bucket: Bucket): Change[] => [remove("Bucket", bucket.name)]

/** Deleting the store: its buckets, its IAM objects, then the `Seaweed`. The plan also deletes the
 * volumes the operator keeps. */
export const deleteObjectStorage = (
  store: Pick<ObjectStorage, "name" | "iam"> & {
    buckets: Pick<Bucket, "name">[]
  },
): Change[] => [
  ...store.buckets.map((b) => remove("Bucket", b.name)),
  ...store.iam.filter((o) => PLURAL[o.kind]).map((o) => remove(o.kind, o.name)),
  remove("Seaweed", store.name),
]

export type BucketProblem = "empty" | "invalid" | "taken"

const BUCKET = rules["S3DestinationFields.bucket"]

export function bucketProblem(bucket: string, taken: string[]): BucketProblem | undefined {
  if (bucket === "") return "empty"
  if (!fits(bucket, BUCKET)) return "invalid"
  if (taken.includes(bucket)) return "taken"
  return undefined
}

/** A store as far as connecting to it goes. */
export function connectable(store: ObjectStorage): Connectable {
  const connection = store.connection ?? {
    host: `${store.name}-s3`,
    port: PORT,
    secretName: "",
    passwordKey: "secretKey",
  }
  return {
    engine: "s3",
    name: store.name,
    connection,
    app: store.connection
      ? {
          username: store.connection.username ?? "",
          secretName: store.connection.secretName,
          passwordKey: store.connection.passwordKey,
        }
      : undefined,
    buckets: store.buckets.map((b) => b.s3Name),
  }
}

/** A store the plan is about to create, for connecting services to it. */
export function pendingObjectStorage(form: NewObjectStorage, project: string): Connectable {
  const user = userOf(form.name)
  return {
    engine: "s3",
    name: form.name,
    connection: {
      host: `${form.name}-s3.${project}.svc`,
      port: PORT,
      username: user,
      secretName: user,
      usernameKey: "accessKey",
      passwordKey: "secretKey",
    },
    app: { username: user, secretName: user, passwordKey: "secretKey" },
    buckets: form.buckets,
  }
}

export const storeAddress = (store: Pick<ObjectStorage, "name">) => ({
  group: GROUP,
  version: "v1",
  resource: "seaweeds",
  name: store.name,
})

/** Growing the volume servers' disks, and the volumes to fill them; the operator grows each claim
 * in place. */
export function growObjectStorage(
  store: Pick<ObjectStorage, "name" | "object">,
  storage: string,
): Change[] {
  type Part = Record<string, unknown>
  type Spec = {
    master?: Part
    volume?: Part & { requests?: Record<string, string> }
  }
  const object = structuredClone(store.object) as { spec?: Spec }
  const spec = (object.spec ??= {})
  const limits = volumeLimits(storage.trim())
  spec.master = { ...spec.master, ...limits.master }
  const volume = (spec.volume = { ...spec.volume, ...limits.volume })
  volume.requests = { ...volume.requests, storage: storage.trim() }
  const { name, ...resource } = storeAddress(store)
  return [
    {
      op: "edit",
      resource,
      name,
      yaml: JSON.stringify(object),
      specOnly: true,
    },
  ]
}

/** Events about the store, its pods and its buckets. */
export function storeEvents(events: Event[], store: ObjectStorage): Event[] {
  const pods = new Set(store.pods.map((p) => p.name))
  const buckets = new Set(store.buckets.map((b) => b.name))
  return events.filter(({ regarding: r }) => {
    if (!r?.name) return false
    if (r.kind === "Seaweed") return r.name === store.name
    if (r.kind === "Bucket") return buckets.has(r.name)
    return r.kind === "Pod" && pods.has(r.name)
  })
}

/** What a key may do in one bucket. */
export type BucketAccess = "read" | "readWrite"

/** The S3 actions of each access, on the bucket and on its objects, as the gateway's policy engine
 * resolves requests: listing and multipart uploads act on the bucket, the rest on objects.
 * https://github.com/seaweedfs/seaweedfs/blob/4.48/weed/s3api/s3_action_resolver.go */
const ACTIONS: Record<BucketAccess, { bucket: string[]; objects: string[] }> = {
  read: {
    bucket: ["s3:ListBucket", "s3:GetBucketLocation"],
    objects: ["s3:GetObject"],
  },
  readWrite: {
    bucket: ["s3:ListBucket", "s3:GetBucketLocation", "s3:ListBucketMultipartUploads"],
    objects: [
      "s3:GetObject",
      "s3:PutObject",
      "s3:DeleteObject",
      "s3:AbortMultipartUpload",
      "s3:ListMultipartUploadParts",
    ],
  },
}

/** The statements that allow `grants`, in the operator's `S3Policy` shape. */
export function keyStatements(grants: Record<string, BucketAccess>): Statement[] {
  return Object.entries(grants).flatMap(([bucket, access]) => [
    { effect: "Allow", actions: ACTIONS[access].bucket, resources: [bucket] },
    {
      effect: "Allow",
      actions: ACTIONS[access].objects,
      resources: [`${bucket}/*`],
    },
  ])
}

const ARN = "arn:aws:s3:::"

/** What a key may do in each bucket, from its statements; `undefined` unless every bucket gets
 * exactly the actions of read, or of read and write (no deny, wildcard, prefix or other action),
 * or when Zeabur cannot read them, so the page never claims more or less than the key may do. */
export function keyGrants(
  key: Pick<AccessKey, "statements">,
): Record<string, BucketAccess> | undefined {
  const allowed = key.statements && allowedActions(key.statements)
  if (!allowed) return undefined
  const grants: Record<string, BucketAccess> = {}
  for (const [bucket, sets] of allowed) {
    const access = (["read", "readWrite"] as const).find(
      (a) => same(sets.bucket, ACTIONS[a].bucket) && same(sets.objects, ACTIONS[a].objects),
    )
    if (!access) return undefined
    grants[bucket] = access
  }
  return grants
}

type Allowed = Map<string, { bucket: Set<string>; objects: Set<string> }>

/** The actions allowed on each bucket and on its objects; `undefined` with a deny, a pattern or a
 * prefix. */
function allowedActions(statements: Statement[]): Allowed | undefined {
  const allowed: Allowed = new Map()
  for (const statement of statements) {
    const targets = statement.resources.map(targetOf)
    if (statement.effect !== "Allow" || targets.includes(undefined)) return undefined
    for (const target of targets as NonNullable<ReturnType<typeof targetOf>>[]) {
      const sets = allowed.get(target.bucket) ?? { bucket: new Set(), objects: new Set() }
      for (const action of statement.actions) sets[target.part].add(action)
      allowed.set(target.bucket, sets)
    }
  }
  return allowed
}

const same = (set: Set<string>, list: string[]) =>
  set.size === list.length && list.every((a) => set.has(a))

/** The bucket a resource names and whether it is the bucket or its objects, from `<bucket>`,
 * `<bucket>/*` or their ARNs; `undefined` for a pattern or a prefix. */
function targetOf(resource: string): { bucket: string; part: "bucket" | "objects" } | undefined {
  const path = resource.replace(ARN, "")
  const objects = path.endsWith("/*")
  const bucket = objects ? path.slice(0, -2) : path
  if (bucket === "" || /[*?/]/.test(bucket)) return undefined
  return { bucket, part: objects ? "objects" : "bucket" }
}

/** The label Zeabur puts on the four objects of a key it makes, with the key's name; Zeabur shows
 * and revokes only keys that carry it. */
export const KEY_LABEL = "zeabur.com/access-key"

/** The objects of a new key named `<store>-<name>`: its user, its key, and a policy that allows
 * `grants` and nothing else, each with {@link KEY_LABEL}. */
export function createKey(
  store: string,
  name: string,
  grants: Record<string, BucketAccess>,
): Change[] {
  const user = `${store}-${name}`
  const ref = { seaweedRef: { name: store } }
  const metadata = { name: user, labels: { [KEY_LABEL]: user } }
  return [
    create({
      apiVersion: API_VERSION,
      kind: "S3Identity",
      metadata,
      spec: ref,
    }),
    create({
      apiVersion: API_VERSION,
      kind: "S3Policy",
      metadata,
      spec: { ...ref, statements: keyStatements(grants) },
    }),
    create({
      apiVersion: API_VERSION,
      kind: "S3PolicyBinding",
      metadata,
      spec: {
        ...ref,
        policyRef: { name: user },
        subjects: [{ kind: "S3Identity", name: user }],
      },
    }),
    create({
      apiVersion: API_VERSION,
      kind: "S3Credentials",
      metadata,
      spec: { ...ref, identityRef: { name: user } },
    }),
  ]
}

/** Revoking a key Zeabur made: its `S3Credentials` first, which stops it, then its binding,
 * policy and user. */
export const revokeKey = (key: Pick<AccessKey, "name">): Change[] =>
  ["S3Credentials", "S3PolicyBinding", "S3Policy", "S3Identity"].map((kind) =>
    remove(kind, key.name),
  )

/** The keys other than `<store>-app`, the one Zeabur makes for services. */
export const scopedKeys = (store: Pick<ObjectStorage, "keys" | "name">): AccessKey[] =>
  store.keys.filter((k) => k.name !== `${store.name}-app`)

export type KeyProblem = "empty" | "invalid" | "reserved" | "taken" | "noBuckets"

const KEY_NAME = /^[a-z0-9]([-a-z0-9]*[a-z0-9])?$/

export function keyProblem(
  store: Pick<ObjectStorage, "name" | "iam">,
  name: string,
  grants: Record<string, BucketAccess>,
): KeyProblem | undefined {
  if (name === "") return "empty"
  const user = `${store.name}-${name}`
  if (!KEY_NAME.test(name) || user.length > 63) return "invalid"
  // `<store>-app` is the key Zeabur makes for services.
  if (name === "app") return "reserved"
  if (store.iam.some((o) => o.name === user)) return "taken"
  if (Object.keys(grants).length === 0) return "noBuckets"
  return undefined
}
