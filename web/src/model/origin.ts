// Where a problem comes from and who can fix it: the diagnosis's `fault`.
import type { Schemas } from "@/api/client"

export type Layer = Schemas.FaultLayer
export type Fixer = Schemas.Fixer

export interface ProblemOrigin {
  origin: Layer
  fixer: Fixer
}

export function originOf(d: Schemas.Diagnosis): ProblemOrigin {
  return { origin: d.fault.layer, fixer: d.fault.fixer }
}

export const originRank: Record<Layer, number> = {
  cluster: 0,
  component: 1,
  zeabur: 2,
  upstream: 3,
  configuration: 4,
  code: 5,
  unknown: 6,
}
