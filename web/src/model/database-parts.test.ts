import { describe, expect, test } from "bun:test";

import {
  databaseEdges,
  databaseNodes,
  engineVersion,
  storageRows,
  versionLabel,
  withoutDatabases,
} from "@/model/database-parts";
import type { Database } from "@/model/databases";
import type { Owner } from "@/model/owners";
import type { Claim, Project, Service } from "@/model/service";

const mongo = {
  kind: "PerconaServerMongoDB",
  engine: "mongodb",
  name: "mongo",
  state: "ready",
  version: "7.0.43-23",
  claims: ["mongod-data-mongo-rs0-0"],
  app: {
    username: "app",
    database: "app",
    secret: "mongo-custom-user-secret",
    passwordKey: "app",
  },
} as Database;

const pg = {
  kind: "Cluster",
  engine: "postgresql",
  name: "pg",
  state: "ready",
  version: "17.2",
  storage: "5Gi",
  claims: ["pg-1"],
  app: {
    username: "app",
    database: "app",
    secret: "pg-app",
    passwordKey: "password",
  },
} as Database;

const service = (name: string, fields: Partial<Service> = {}) =>
  ({
    kind: "Deployment",
    name,
    containers: [],
    pods: [],
    ...fields,
  }) as unknown as Service;

const owner = (kind: string, name: string, engine?: string): Owner =>
  ({
    id: `${kind}/${name}`,
    apiVersion: "example.com/v1",
    kind,
    metadata: { name, uid: `uid-${kind}-${name}` },
    engine,
  }) as unknown as Owner;

const psmdb = owner("PerconaServerMongoDB", "mongo", "MongoDB");

const ownedBy = (root: Owner) => ({
  ownerReferences: [{ uid: root.metadata.uid, controller: true }],
});

const rs0 = service("mongo-rs0", {
  kind: "StatefulSet",
  ...ownedBy(psmdb),
} as Partial<Service>);

const reader = (name: string, secret: string) =>
  service(name, {
    containers: [
      {
        name,
        env: [
          { name: "URL", source: { kind: "Secret", name: secret, key: "uri" } },
        ],
      },
    ],
  } as unknown as Partial<Service>);

const api = reader("api", "pg-app");
const editor = reader("editor", "mongo-custom-user-secret");

const project = {
  owners: [psmdb],
  services: [api, editor, rs0],
  connections: [
    {
      from: { kind: "Deployment", name: "editor" },
      to: { kind: "StatefulSet", name: "mongo-rs0" },
      inferred: true,
      evidence: [],
    },
    {
      from: { kind: "Deployment", name: "api" },
      to: { kind: "Deployment", name: "editor" },
      inferred: false,
      evidence: [],
    },
  ],
  resources: [],
} as unknown as Project;

const claim = (
  name: string,
  services: Service[],
  fields: Partial<Claim> = {},
): Claim => ({
  name,
  services,
  orphan: false,
  ...fields,
});

describe("a database's own workloads", () => {
  test("are not services of the project, nor ends of its connections", () => {
    const rest = withoutDatabases(project);
    expect(rest.services.map((s) => s.name)).toStrictEqual(["api", "editor"]);
    expect(rest.connections.map((c) => c.to.name)).toStrictEqual(["editor"]);
  });

  test("are found whatever their labels, under an owner that is not a database", () => {
    const backup = {
      ...owner("Backup", "nightly"),
      metadata: { name: "nightly", uid: "b" },
    };
    const job = service("nightly", {
      kind: "Job",
      ownerReferences: [{ uid: "b", controller: true }],
    } as Partial<Service>);
    const plain = {
      ...project,
      owners: [psmdb, backup],
      services: [api, job, rs0],
    } as Project;
    expect(withoutDatabases(plain).services.map((s) => s.name)).toStrictEqual([
      "api",
      "nightly",
    ]);
  });

  test("leave a project without any as it is", () => {
    const plain = { ...project, services: [api], connections: [] };
    expect(withoutDatabases(plain)).toBe(plain);
  });
});

describe("the map's databases", () => {
  test("take the connections to their workloads and each reader of the app Secret", () => {
    const edges = databaseEdges(project, [mongo, pg]);
    expect(edges.map((e) => `${e.from} ${e.to}`).toSorted()).toStrictEqual([
      "Deployment/api database:postgresql/pg",
      "Deployment/editor database:mongodb/mongo",
    ]);
    expect(edges.find((e) => e.to === "database:mongodb/mongo")?.inferred).toBe(
      true,
    );
  });

  test("send a connection to the database whose kind runs the workload", () => {
    const community = {
      ...mongo,
      kind: "MongoDBCommunity",
      provider: "mongodb-kubernetes",
      unmanaged: true,
      app: undefined,
    } as Database;
    const root = owner("MongoDBCommunity", "mongo", "MongoDB");
    const members = service("mongo-svc", {
      kind: "StatefulSet",
      ...ownedBy(root),
    } as Partial<Service>);
    const both = {
      ...project,
      owners: [psmdb, root],
      services: [editor, members],
      connections: [
        {
          from: { kind: "Deployment", name: "editor" },
          to: { kind: "StatefulSet", name: "mongo-svc" },
          inferred: true,
          evidence: [],
        },
      ],
    } as unknown as Project;
    const edges = databaseEdges(both, [
      { ...mongo, app: undefined } as Database,
      community,
    ]);
    expect(edges.map((e) => `${e.from} ${e.to}`)).toStrictEqual([
      "Deployment/editor database:mongodb-kubernetes/mongo",
    ]);
  });

  test("show each member's volume with the claim's size when the database names none", () => {
    const [node] = databaseNodes(
      [mongo],
      [claim("mongod-data-mongo-rs0-0", [rs0], { size: "10Gi" })],
    );
    expect(node?.volumes).toStrictEqual([
      { name: "mongod-data-mongo-rs0-0", size: "10Gi" },
    ]);
    expect(node?.health).toBe("ok");
  });
});

describe("the Storage card", () => {
  test("lists a database's volumes as one row under the database", () => {
    const rows = storageRows(
      [
        claim("mongod-data-mongo-rs0-0", [rs0], { sizeBytes: 10 * 2 ** 30 }),
        claim("pg-1", []),
        claim("uploads", [api], { sizeBytes: 2 ** 30 }),
      ],
      [mongo, pg],
      [psmdb],
    );
    expect(rows.map((r) => [r.key, r.database?.name, r.bytes])).toStrictEqual([
      ["database:mongodb/mongo", "mongo", 10 * 2 ** 30],
      ["database:postgresql/pg", "pg", 5 * 2 ** 30],
      ["uploads", undefined, 2 ** 30],
    ]);
    expect(rows[0]?.claims[0]?.services).toStrictEqual([]);
  });

  test("keeps a database's volume that a service also mounts as its own row", () => {
    const rows = storageRows([claim("pg-1", [api])], [pg], [psmdb]);
    expect(rows.map((r) => [r.key, r.database])).toStrictEqual([
      ["pg-1", undefined],
    ]);
  });
});

describe("a database's version", () => {
  test("reads as the create form offers it", () => {
    expect(versionLabel("mongodb", "7.0.43-23")).toBe("7.0");
    expect(versionLabel("postgresql", "17.2")).toBe("17");
    expect(versionLabel("postgresql", "latest")).toBe("latest");
    expect(versionLabel("mongodb", undefined)).toBe("");
    expect(engineVersion(mongo)).toBe("MongoDB 7.0");
    expect(engineVersion({ engine: "postgresql", version: null })).toBe(
      "PostgreSQL",
    );
  });
});
