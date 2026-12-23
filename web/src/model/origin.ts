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
