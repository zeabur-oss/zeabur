import { describe, expect, test } from "bun:test"

import {
  type AccessKey,
  bucketProblem,
  createKey,
  createObjectStorage,
  keyGrants,
  keyProblem,
  keyStatements,
  revokeKey,
  scopedKeys,
  deleteObjectStorage,
  growObjectStorage,
  newObjectStorage,
} from "@/model/object-storage"
import { at, origin } from "@/test/fixtures"

type Made = { [key: string]: unknown }
const isMade = (object: unknown): object is Made =>
  typeof object === "object" && object !== null && "kind" in object && "metadata" in object
const made = (changes: ReturnType<typeof createObjectStorage>) =>
  changes.flatMap((c) => (c.op === "create" && isMade(c.object) ? [c.object] : []))

describe("object storage", () => {
  test("a new store is a Seaweed, one IAM user with full access, and its buckets", () => {
    const objects = made(createObjectStorage({ ...newObjectStorage(), buckets: ["uploads"] }))
    expect(
      objects.map((o) => `${String(at(o, "kind"))}/${String(at(o, "metadata", "name"))}`),
    ).toEqual([
      "Seaweed/files",
      "S3Identity/files-app",
      "S3Credentials/files-app",
      "S3Policy/files-app",
      "S3PolicyBinding/files-app",
      "Bucket/files-uploads",
    ])
    const seaweed = objects[0]
    for (const part of ["master", "volume", "filer", "s3"])
      expect(at(seaweed, "spec", part, "podSecurityContext", "runAsNonRoot")).toBe(true)
    expect(at(seaweed, "spec", "master", "persistence", "enabled")).toBe(true)
    expect(at(objects[5], "spec")).toMatchObject({
      name: "uploads",
      seaweedRef: { name: "files" },
    })
  })

  test("every SeaweedFS server asks for CPU and memory and has a memory limit", () => {
    const [seaweed] = made(createObjectStorage({ ...newObjectStorage(), storage: "20Gi" }))
    for (const part of ["master", "volume", "filer", "s3"]) {
      expect(at(seaweed, "spec", part, "requests", "cpu")).toBeString()
      expect(at(seaweed, "spec", part, "requests", "memory")).toBeString()
      expect(at(seaweed, "spec", part, "limits", "memory")).toBeString()
    }
    expect(at(seaweed, "spec", "volume", "requests", "storage")).toBe("20Gi")
  })

  test.each([
    ["3Gi", 3 * 1024],
    ["10Gi", 10 * 1024],
    ["10Ti", 10 * 1024 * 1024],
  ])("a %s store has volumes for many buckets within its disk", (storage, mib) => {
    const [seaweed] = made(createObjectStorage({ ...newObjectStorage(), storage }))
    const size = Number(at(seaweed, "spec", "master", "volumeSizeLimitMB"))
    const count = Number(at(seaweed, "spec", "volume", "maxVolumeCounts"))
    expect(count).toBeGreaterThanOrEqual(7 * 10)
    expect(size).toBeLessThanOrEqual(30_000)
    expect(size * count).toBeLessThanOrEqual(mib)
    expect(size * (count + 1)).toBeGreaterThan(mib)
  })

  test("deleting goes through the buckets and IAM objects before the Seaweed", () => {
    const store = {
      name: "files",
      buckets: [{ name: "files-uploads" }],
      iam: [origin("S3Identity", "files-app"), origin("S3Credentials", "files-app")],
    }
    expect(deleteObjectStorage(store).map((c) => c.op === "delete" && c.resource.resource)).toEqual(
      ["buckets", "s3identities", "s3credentials", "seaweeds"],
    )
  })

  test("growing the disks changes only the spec, keeping its other requests", () => {
    const store = {
      name: "files",
      object: { spec: { volume: { requests: { cpu: "1", storage: "10Gi" } } } },
    }
    const [grow] = growObjectStorage(store, " 20Gi ")
    expect(grow).toMatchObject({ op: "edit", name: "files", specOnly: true })
    const yaml = grow?.op === "edit" ? JSON.parse(grow.yaml) : undefined
    expect(yaml.spec.volume.requests).toEqual({ cpu: "1", storage: "20Gi" })
    const { volumeSizeLimitMB: size } = yaml.spec.master
    expect(size * yaml.spec.volume.maxVolumeCounts).toBeGreaterThan(10 * 1024)
  })

  test("bucket names follow the server's bucket rule", () => {
    expect(bucketProblem("uploads", [])).toBeUndefined()
    expect(bucketProblem("", [])).toBe("empty")
    expect(bucketProblem("Up", [])).toBe("invalid")
    expect(bucketProblem("ab", [])).toBe("invalid")
    expect(bucketProblem("uploads", ["uploads"])).toBe("taken")
  })

  test("a key is a user, a policy that allows only its buckets, its binding and its key", () => {
    const objects = made(createKey("files", "cdn", { media: "read", uploads: "readWrite" }))
    expect(
      objects.map((o) => `${String(at(o, "kind"))}/${String(at(o, "metadata", "name"))}`),
    ).toEqual([
      "S3Identity/files-cdn",
      "S3Policy/files-cdn",
      "S3PolicyBinding/files-cdn",
      "S3Credentials/files-cdn",
    ])
    const statements = at(objects[1], "spec", "statements") as {
      actions: string[]
      resources: string[]
    }[]
    expect(statements.map((s) => s.resources)).toEqual([
      ["media"],
      ["media/*"],
      ["uploads"],
      ["uploads/*"],
    ])
    const media = statements.slice(0, 2).flatMap((s) => s.actions)
    expect(media).not.toContain("s3:PutObject")
    expect(media).not.toContain("s3:DeleteObject")
    expect(statements[3].actions).toEqual(
      expect.arrayContaining(["s3:PutObject", "s3:DeleteObject"]),
    )
    expect(at(objects[2], "spec", "subjects")).toEqual([{ kind: "S3Identity", name: "files-cdn" }])
  })

  test("a key's buckets and access read back from its statements", () => {
    const grants = { media: "read", uploads: "readWrite" } as const
    expect(keyGrants({ statements: keyStatements(grants) })).toEqual(grants)
    const arn = keyStatements({ media: "read" }).map((s) => ({
      ...s,
      resources: s.resources.map((r) => `arn:aws:s3:::${r}`),
    }))
    expect(keyGrants({ statements: arn })).toEqual({ media: "read" })
  })

  test.each([
    ["no statements Zeabur can read", undefined],
    ["a deny", [{ effect: "Deny", actions: ["s3:GetObject"], resources: ["media/*"] }]],
    ["every action", [{ effect: "Allow", actions: ["s3:*"], resources: ["media/*"] }]],
    [
      "another action",
      [
        {
          effect: "Allow",
          actions: ["s3:PutBucketPolicy"],
          resources: ["media"],
        },
      ],
    ],
    ["every bucket", [{ effect: "Allow", actions: ["s3:GetObject"], resources: ["*"] }]],
    ["a bucket pattern", [{ effect: "Allow", actions: ["s3:GetObject"], resources: ["med*/*"] }]],
    [
      "a prefix",
      [
        {
          effect: "Allow",
          actions: ["s3:GetObject"],
          resources: ["media/a/*"],
        },
      ],
    ],
    ["only a delete", [{ effect: "Allow", actions: ["s3:DeleteObject"], resources: ["media/*"] }]],
    ["only a listing", [{ effect: "Allow", actions: ["s3:ListBucket"], resources: ["media"] }]],
    [
      "a download allowed on the bucket",
      [
        {
          effect: "Allow",
          actions: ["s3:ListBucket", "s3:GetBucketLocation", "s3:GetObject"],
          resources: ["media"],
        },
      ],
    ],
  ])("a key whose policy has %s is not shown as limited", (_, statements) => {
    expect(keyGrants({ statements })).toBeUndefined()
  })

  test("revoking a key deletes its key, then its user, policy and binding when they serve it alone", () => {
    const store = {
      iam: [
        origin("S3Identity", "files-cdn"),
        origin("S3Policy", "files-cdn"),
        origin("S3PolicyBinding", "files-cdn"),
        origin("S3Credentials", "files-cdn"),
        origin("S3Identity", "files-app"),
      ],
    }
    const names = (sole: boolean) =>
      revokeKey(store, { name: "files-cdn", sole }).map((c) =>
        c.op === "delete" ? `${c.resource.resource}/${c.name}` : c.op,
      )
    expect(names(false)).toEqual(["s3credentials/files-cdn"])
    expect(names(true)).toEqual([
      "s3credentials/files-cdn",
      "s3policybindings/files-cdn",
      "s3policies/files-cdn",
      "s3identities/files-cdn",
    ])
  })

  test("a key's name is checked against the store's users and needs a bucket", () => {
    const store = { name: "files", iam: [origin("S3Identity", "files-app")] }
    const some = { media: "read" } as const
    expect(keyProblem(store, "", some)).toBe("empty")
    expect(keyProblem(store, "Cdn", some)).toBe("invalid")
    expect(keyProblem(store, "x".repeat(58), some)).toBe("invalid")
    expect(keyProblem(store, "app", some)).toBe("taken")
    expect(keyProblem(store, "cdn", {})).toBe("noBuckets")
    expect(keyProblem(store, "cdn", some)).toBeUndefined()
  })

  test("every key but the one Zeabur makes for services is managed, even the one services use", () => {
    const key = (name: string) => ({ name }) as AccessKey
    const store = { name: "files", keys: [key("files-app"), key("files-cdn"), key("files-owner")] }
    expect(scopedKeys(store).map((k) => k.name)).toEqual(["files-cdn", "files-owner"])
  })
})
