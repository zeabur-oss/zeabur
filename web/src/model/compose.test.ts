import { describe, expect, test } from "bun:test"

import {
  composeChange,
  composeChoices,
  differences,
  managedOffer,
  type ComposeService,
  type Conversion,
} from "@/model/compose"
import { present } from "@/test/present"

// What the server answers for a web app with PostgreSQL and Valkey (zeabur-plan's compose tests).
const conversion: Conversion = {
  waitImage: "busybox:1.37.0",
  missingEnvFiles: [],
  unset: [],
  services: [
    {
      name: "cache",
      composeName: "cache",
      image: "valkey/valkey:8",
      counterpart: "dragonfly",
      managed: { port: 6379, members: 2, storage: "1Gi", version: "1.36.0" },
      ports: [6379],
      published: false,
      variables: [],
      volumes: [],
      dependsOn: [],
      replicas: 1,
      findings: [],
    },
    {
      name: "db",
      composeName: "db",
      image: "postgres:16",
      counterpart: "postgresql",
      managed: { port: 5432, members: 1, storage: "5Gi" },
      ports: [5432],
      published: false,
      variables: [{ name: "POSTGRES_PASSWORD", value: "s3cret" }],
      volumes: [{ name: "db-data", mountPath: "/var/lib/postgresql/data", readOnly: false }],
      dependsOn: [],
      replicas: 1,
      findings: [],
    },
    {
      name: "web",
      composeName: "web",
      image: "ghcr.io/acme/web:1.4",
      args: ["node", "server.js"],
      ports: [3000],
      published: true,
      variables: [
        { name: "LOG", value: "info" },
        {
          name: "DATABASE_URL",
          value: "postgres://acme:s3cret@db:5432/acme",
          refers: { service: "db", part: "url" },
        },
        { name: "DB_HOST", value: "db:5432", refers: { service: "db", part: "host" } },
        { name: "DB_PASSWORD", value: "s3cret", refers: { service: "db", part: "password" } },
        {
          name: "REDIS_URL",
          value: "redis://cache:6379",
          refers: { service: "cache", part: "url" },
        },
      ],
      volumes: [],
      dependsOn: ["cache", "db"],
      replicas: 3,
      findings: [],
    },
  ],
}

describe("composeChange", () => {
  test("sends a domain only for a service that runs its image and has a port", () => {
    const file = { yaml: "services: {}", envFiles: { ".env": "A=1" } }
    const published = new Map([
      ["web", "web.example.com"],
      ["db", "db.example.com"],
      ["gone", "gone.example.com"],
    ])
    expect(
      composeChange(file, composeChoices(conversion.services, new Set(["db"]), published)),
    ).toEqual({
      op: "compose",
      ...file,
      managed: ["db"],
      published: { web: "web.example.com" },
    })
  })
})

describe("differences", () => {
  test("list what the operator's service does unlike the Compose service", () => {
    const [cache, db] = conversion.services as [ComposeService, ComposeService]
    expect(differences(db)).toEqual([
      { kind: "volumes", paths: ["/var/lib/postgresql/data"], gib: 5 },
      { kind: "variables", names: ["POSTGRES_PASSWORD"] },
    ])
    const custom = {
      ...db,
      image: "postgres:latest",
      args: ["-c", "fsync=off"],
      ports: [15432],
      managed: { port: 5432, members: 1, storage: "5Gi", version: "18" },
    }
    expect(differences(custom).map((d) => d.kind)).toEqual([
      "version",
      "command",
      "ports",
      "volumes",
      "variables",
    ])
    expect(differences(cache)).toEqual([
      { kind: "version", image: "valkey/valkey:8", version: "1.36.0" },
      { kind: "instances", from: 1, to: 2 },
    ])
  })
})

describe("managedOffer", () => {
  const cache = present(conversion.services[0])
  const db = present(conversion.services[1])
  const yes = () => true
  test("says why a database stays an image", () => {
    expect(managedOffer(db, { postgresql: "installed" }, yes)).toEqual({ engine: "postgresql" })
    expect(managedOffer(db, { postgresql: "not-installed" }, yes)).toEqual({
      kept: "notInstalled",
    })
    expect(managedOffer(cache, {}, yes)).toEqual({ kept: "unknown" })
    expect(managedOffer(db, { postgresql: "installed" }, () => false)).toEqual({ kept: "role" })
    const minio = { ...db, image: "minio/minio", counterpart: "objectStorage" as const }
    expect(managedOffer(minio, { objectStorage: "installed" }, yes)).toEqual({
      engine: "objectStorage",
    })
    expect(
      managedOffer(minio, { objectStorage: "installed" }, (e) => e !== "objectStorage"),
    ).toEqual({ kept: "role" })
  })
})
