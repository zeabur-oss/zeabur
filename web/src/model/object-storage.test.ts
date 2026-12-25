import { describe, expect, test } from "bun:test"

import {
  type AccessKey,
  bucketProblem,
  createKey,
  createObjectStorage,
  keyGrants,
  keyProblem,
  keyStatements,
  reachesAll,
  revokeKey,
  scopedKeys,
  deleteObjectStorage,
  newObjectStorage,
} from "@/model/object-storage"
import { at, engineTemplates, origin } from "@/test/fixtures"

type Made = { [key: string]: unknown }
const isMade = (object: unknown): object is Made =>
  typeof object === "object" && object !== null && "kind" in object && "metadata" in object
const made = (changes: ReturnType<typeof createObjectStorage>) =>
  changes.flatMap((c) => (c.op === "create" && isMade(c.object) ? [c.object] : []))

describe("object storage", () => {
  test("a new store is the catalog's template, one IAM user with full access, and its buckets", () => {
    const templates = engineTemplates()
    const form = { ...newObjectStorage(templates), storageClass: "ssd", buckets: ["uploads"] }
    const changes = createObjectStorage(form, templates)
    expect(changes[0]).toMatchObject({
      op: "template",
      template: "seaweedfs",
      inputs: { storeName: "files", storage: "10Gi", storageClass: "ssd" },
    })
    const objects = made(changes)
    expect(
      objects.map((o) => `${String(at(o, "kind"))}/${String(at(o, "metadata", "name"))}`),
    ).toEqual([
      "S3Identity/files-app",
      "S3Credentials/files-app",
      "S3Policy/files-app",
      "S3PolicyBinding/files-app",
      "Bucket/files-uploads",
    ])
    expect(at(objects[4], "spec")).toMatchObject({
      name: "uploads",
      seaweedRef: { name: "files" },
    })
  })

  test("deleting goes through the buckets and IAM objects before the Seaweed", () => {
    const store = {
      name: "files",
      buckets: [{ name: "files-uploads" }],
      iam: [origin("S3Identity", "files-app"), origin("S3Credentials", "files-app")],
    }
    const changes = deleteObjectStorage(store)
    expect(changes.map((c) => c.op === "delete" && c.resource.resource)).toEqual([
      "buckets",
      "s3identities",
      "s3credentials",
      "seaweeds",
    ])
    // With the service account and the administrator key made for it.
    expect(changes.at(-1)).toMatchObject({ name: "files", owned: true })
  })

  test("bucket names follow the server's bucket rule", () => {
    expect(bucketProblem("uploads", [])).toBeUndefined()
    expect(bucketProblem("", [])).toBe("empty")
    expect(bucketProblem("Up", [])).toBe("invalid")
    expect(bucketProblem("ab", [])).toBe("invalid")
    expect(bucketProblem("uploads", ["uploads"])).toBe("taken")
  })

  test("a key is a user, a policy that allows only its buckets, its binding and its key, labelled", () => {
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

  test.each([
    [
      "every action on everything",
      [{ effect: "Allow", actions: ["s3:*"], resources: ["*"] }],
      true,
    ],
    ["one bucket", [{ effect: "Allow", actions: ["s3:*"], resources: ["media"] }], false],
    ["reading only", [{ effect: "Allow", actions: ["s3:GetObject"], resources: ["*"] }], false],
    [
      "a deny beside it",
      [
        { effect: "Allow", actions: ["*"], resources: ["*"] },
        { effect: "Deny", actions: ["s3:DeleteObject"], resources: ["*"] },
      ],
      false,
    ],
    ["no policy", undefined, false],
  ])("full access is claimed only for all of it: %s", (_, statements, all) => {
    expect(reachesAll({ statements })).toBe(all)
  })

  test("revoking a key deletes the objects the server names, in its order", () => {
    const objects = [
      { kind: "S3Credentials", name: "partner" },
      { kind: "S3Identity", name: "partner-user" },
    ]
    const names = revokeKey({ type: "deletes", objects }).map((c) =>
      c.op === "delete" ? `${c.resource.resource}/${c.name}` : c.op,
    )
    expect(names).toEqual(["s3credentials/partner", "s3identities/partner-user"])
  })

  test("a key's name is checked against the store's users and app, and needs a bucket", () => {
    const store = { name: "files", iam: [origin("S3Identity", "files-media")] }
    const some = { media: "read" } as const
    expect(keyProblem(store, "", some)).toBe("empty")
    expect(keyProblem(store, "Cdn", some)).toBe("invalid")
    expect(keyProblem(store, "x".repeat(58), some)).toBe("invalid")
    expect(keyProblem(store, "media", some)).toBe("taken")
    expect(keyProblem(store, "app", some)).toBe("reserved")
    expect(keyProblem(store, "cdn", {})).toBe("noBuckets")
    expect(keyProblem(store, "cdn", some)).toBeUndefined()
  })

  test("every key but the one Zeabur makes for services is listed, even the one services use", () => {
    const key = (name: string) => ({ name }) as AccessKey
    const store = { name: "files", keys: [key("files-app"), key("files-cdn"), key("files-owner")] }
    expect(scopedKeys(store).map((k) => k.name)).toEqual(["files-cdn", "files-owner"])
  })
})
