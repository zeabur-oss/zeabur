import { describe, expect, test } from "bun:test"

import {
  deletion,
  keyAddress,
  keyUid,
  type AccessKey,
  bucketProblem,
  createKey,
  keyGrants,
  keyProblem,
  keyStatements,
  revokedOutside,
  scopedKeys,
  newObjectStorage,
} from "@/model/object-storage"
import { at, engineTemplates, origin } from "@/test/fixtures"

type Made = { [key: string]: unknown }
const isMade = (object: unknown): object is Made =>
  typeof object === "object" && object !== null && "kind" in object && "metadata" in object
const made = (changes: ReturnType<typeof createKey>) =>
  changes.flatMap((c) => (c.op === "create" && isMade(c.object) ? [c.object] : []))

describe("object storage", () => {
  test("a deletion names the store or key that was shown", () => {
    const cdn = { ...origin("S3Credentials", "files-cdn"), uid: "shown" }
    const revocation = { type: "deletes" as const, objects: [origin("S3Identity", "cdn"), cdn] }
    expect(
      deletion(keyAddress("files-cdn"), keyUid({ name: "files-cdn", revocation })),
    ).toMatchObject({ op: "delete", name: "files-cdn", uid: "shown" })
  })

  test("a new store starts with the disk of the catalog's template", () => {
    expect(newObjectStorage(engineTemplates())).toMatchObject({ name: "files", storage: "10Gi" })
    expect(newObjectStorage().storage).toBe("")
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
    expect(keyGrants(keyStatements(grants))).toEqual(grants)
    const arn = keyStatements({ media: "read" }).map((s) => ({
      ...s,
      resources: s.resources.map((r) => `arn:aws:s3:::${r}`),
    }))
    expect(keyGrants(arn)).toEqual({ media: "read" })
  })

  test.each([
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
    expect(keyGrants(statements)).toBeUndefined()
  })

  test("objects made outside Zeabur that go with a key are named", () => {
    const revocation = {
      type: "deletes" as const,
      objects: [
        { kind: "S3Credentials", name: "partner" },
        { kind: "S3Policy", name: "partner" },
      ],
    }
    expect(revokedOutside({ access: { type: "outside" }, revocation })).toEqual(["S3Policy"])
    expect(revokedOutside({ access: { type: "applying" }, revocation })).toEqual([])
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
