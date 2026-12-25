// What this browser last read from the cluster, so a page can still name the cluster and its
// projects while the cluster cannot be reached. Kept per viewer; never a source of truth.
import * as z from "zod/mini"

import type { Schemas } from "@/api/client"
import { persisted } from "@/lib/stores"

const key = "zeabur.lastKnown"

const stored = z.object({
  /** When the cluster last answered (ms since the epoch). */
  at: z.optional(z.number()),
  cluster: z.optional(z.string()),
  projects: z.optional(z.array(z.custom<Schemas.ProjectSummary>())),
  servers: z.optional(z.array(z.custom<Schemas.NodeView>())),
})

export type LastKnown = z.output<typeof stored>

const known = persisted(key, stored, {})

export const lastKnown = known.get

/** For the next person to sign in here, who may not be allowed to see it. */
export const forgetKnown = () => known.set({})

export function rememberKnown(patch: LastKnown) {
  const next = { ...known.get(), ...patch }
  if (JSON.stringify(next) !== JSON.stringify(known.get())) known.set(next)
}
