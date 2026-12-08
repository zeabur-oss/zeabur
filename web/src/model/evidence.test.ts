import { describe, expect, it } from "bun:test"

import type { Translate } from "@/i18n"
import type { Edge } from "@/model/connections"
import { edgeText } from "@/model/evidence"

const t = ((key: string, ...args: unknown[]) =>
  key === "edge.reasons"
    ? (args[0] as string[]).join(" · ")
    : `${key} ${args.join(" ")}`) as Translate

const env = (container: string, variable: string) =>
  ({ type: "envValue", container, service: "mariadb", variable }) as const

describe("edgeText", () => {
  it("says the same variable once when several containers set it", () => {
    const edge: Edge = {
      id: "e",
      from: "Deployment/wordpress",
      to: "StatefulSet/mariadb",
      inferred: false,
      evidence: [
        { type: "sharedObject", object: { kind: "Secret", name: "wordpress-secrets" } },
        env("php", "WORDPRESS_DB_HOST"),
        env("init", "WORDPRESS_DB_HOST"),
        env("nginx", "WORDPRESS_DB_HOST"),
      ],
    }
    expect(edgeText(edge, t)).toBe(
      "edge.sharedSecret wordpress-secrets · edge.env WORDPRESS_DB_HOST",
    )
  })
})
