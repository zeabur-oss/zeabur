// A form that deploys without a review: when its plan has something to decide first, and what a
// template makes, said before it is made.
import type { Schemas } from "@/api/client"
import type { AppTemplate } from "@/model/app-templates"

type Plan = Pick<Schemas.PlanResponse, "risk" | "warnings" | "objects">

/** Warnings that ask for nothing: the certificate that will come, and a template whose pods
 * already choose the nodes they run on. */
const informs = (warning: Schemas.PlanWarning) =>
  warning.type === "httpsCertificate" || (warning.type === "someNodes" && warning.selected)

/** Whether a person must see the plan before it is applied: a high risk, a warning, a field
 * another tool holds, or a warning of Kubernetes itself. */
export const needsDecision = ({ risk, warnings, objects }: Plan) =>
  risk.level === "high" ||
  !warnings.every(informs) ||
  objects.some((o) => !!o.conflicts?.length || !!o.warnings?.length)

/** What a deploy of `template` makes: the service or database it is for, the databases only it
 * uses, and the services beside them. */
export function madeBy(template: AppTemplate) {
  const { main, services } = template
  const first = main ? main.name : services[0]?.name
  const rest = services.filter((s) => s.name !== first)
  return {
    first,
    stores: rest.flatMap(({ name, engine }) => (engine ? [{ name, engine }] : [])),
    others: rest.filter((s) => !s.engine).map((s) => s.name),
  }
}
