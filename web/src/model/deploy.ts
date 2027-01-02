// What a template makes, said before it is made.
import type { AppTemplate } from "@/model/app-templates"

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
