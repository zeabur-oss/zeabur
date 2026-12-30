// What the Objects pages call an object, and in a sentence what it is for.
import type { Schemas } from "@/api/client"
import type { Translate } from "@/i18n"
import { sameRef, type Ref } from "@/lib/objects"
import {
  alsoUsedBy,
  loginOf,
  purposeOf,
  type Placed,
  type Placement,
  type Purpose,
  type Reason,
} from "@/model/object-map"
import type { ValueType } from "@/model/kind-schema"
import type { Route } from "@/model/service"
import type { YamlProblem } from "@/model/yaml-check"

export const label = ({ kind, name }: Pick<Ref, "kind" | "name">) => `${kind}/${name}`

export interface ObjectWords {
  title: string
  /** What it is for. */
  why: string
  hosts?: string
}

/** `root` is the name of the service, database or object store whose objects are shown. */
export function objectWords(
  t: Translate,
  placement: Placement,
  placed: Placed,
  root?: string,
  routes?: Route[],
): ObjectWords {
  const purpose = purposeOf(placement, placed)
  if (purpose === "domain" && routes) return domainWords(t, placement, placed.object, routes)
  const login = loginOf(placed)
  if (login) {
    const own = placed.roots.length === 1 || login.name === root
    return {
      title: t("objects.login", login.name),
      why: own || !root ? t("objects.loginOwn") : t("objects.loginOf", root, login.name),
    }
  }
  if (purpose === "runs") return { title: t("objects.is.runs"), why: runsWhy(t, placed) }
  if (purpose === "other" || purpose === "login")
    return { title: placed.object.kind, why: otherWhy(t, placed, root) }
  return purposeWords(t, purpose, root ?? alsoUsedBy(placed, undefined)[0])
}

function domainOf(placement: Placement, ref: Ref, routes: Route[]) {
  const routeFor = (object: Ref) =>
    routes.find((r) => r.origin.kind === object.kind && r.name === object.name)
  const route = routeFor(ref)
  if (route)
    return { hosts: route.hostnames, page: ref.kind === "HTTPRoute" && route.maintenance?.length }
  const owner = placement.relations.find(
    (r) => r.kind === "owner" && sameRef(r.from, ref) && r.to.kind === "Ingress",
  )
  const maintenance = owner ? routeFor(owner.to)?.maintenance : undefined
  return {
    // The owner combines hosts from all its maintenance Ingresses.
    hosts: maintenance?.length === 1 ? maintenance : undefined,
    page: !!maintenance,
  }
}

function domainWords(t: Translate, placement: Placement, ref: Ref, routes: Route[]) {
  const { hosts, page } = domainOf(placement, ref, routes)
  return {
    title: t(page ? "objects.maintenance" : "objects.is.domain"),
    why: t(page ? "objects.maintenanceWhy" : "objects.why.domain"),
    hosts: hosts && (hosts.length ? t("common.list", hosts) : t("objects.allHosts")),
  }
}

function runsWhy(t: Translate, { object }: Placed) {
  if (object.kind === "CronJob") return t("objects.why.schedule")
  return object.kind === "Job" ? t("objects.why.job") : t("objects.why.runs")
}

const otherWhy = (t: Translate, { madeBy }: Placed, root: string | undefined) =>
  madeBy ? t("objects.madeBy", label(madeBy)) : root ? t("objects.partOf", root) : ""

/** The words of a purpose; those that name the service leave it out when it is not known. */
function purposeWords(
  t: Translate,
  purpose: Exclude<Purpose, "login" | "other" | "runs">,
  root?: string,
): ObjectWords {
  const title = t(`objects.is.${purpose}`)
  switch (purpose) {
    case "variables":
    case "files":
    case "secretVariables":
    case "secretFiles":
      return { title, why: root ? t(`objects.why.${purpose}`, root) : "" }
    default:
      return { title, why: t(`objects.why.${purpose}`) }
  }
}

export const absentTitle = (t: Translate, purpose: Purpose, ref: Ref) =>
  purpose === "login" || purpose === "other" || purpose === "runs"
    ? ref.kind
    : t(`objects.is.${purpose}`)

/** Why an object belongs to nothing. */
export function unplacedWords(t: Translate, { reason }: Schemas.Unplaced): string {
  switch (reason.type) {
    case "notReferenced":
      return t("objects.unplaced.notReferenced")
    case "namesNothing":
      return t("objects.unplaced.namesNothing")
    case "selectsNothing":
      return t("objects.unplaced.selectsNothing")
    case "missing":
      return t("objects.unplaced.missing", label(reason.object))
    case "onlyTiedTo":
      return t("objects.unplaced.onlyTiedTo", label(reason.object))
    case "unreadParent":
      return t("objects.unplaced.unread", label(reason.object))
    case "unreadKinds":
      return t(
        "objects.unplaced.unread",
        t(
          "common.list",
          reason.kinds.map((k) => k.kind),
        ),
      )
  }
}

/** The object as the list names it. */
function called(t: Translate, placement: Placement, ref: Ref) {
  const placed = placement.objects.find((o) => sameRef(o.object, ref))
  return placed ? `${objectWords(t, placement, placed).title} ${ref.name}` : label(ref)
}

export const reasonWords = (
  t: Translate,
  placement: Placement,
  { holder, field, other, own }: Reason,
) =>
  own
    ? t("objects.pointsTo", field, called(t, placement, other))
    : t("objects.namedIn", called(t, placement, holder), field)

export const typeName = (t: Translate, type: ValueType) => t(`yaml.type.${type}`)

/** What is wrong, and what may be meant. */
export function problemWords(t: Translate, problem: YamlProblem): { is: string; hint?: string } {
  const meant =
    "nearest" in problem && problem.nearest ? t("yaml.meant", problem.nearest) : undefined
  switch (problem.type) {
    case "syntax":
      return { is: t("yaml.syntax"), hint: t("yaml.syntaxHint") }
    case "unknown":
      return { is: t("yaml.unknown", problem.field), hint: meant }
    case "required":
      return { is: t("yaml.required", problem.field) }
    case "wrongType":
      return {
        is: t("yaml.wrongType", problem.field, typeName(t, problem.expected)),
        hint: problem.unquoted ? t("yaml.quote") : undefined,
      }
    case "notAllowed":
      return {
        is: t("yaml.notAllowed", problem.field, problem.value),
        hint: meant ?? t("yaml.allowed", t("common.list", problem.allowed.slice(0, 5))),
      }
    case "missingObject":
      return {
        is: t("yaml.missingObject", label(problem)),
        hint: meant ?? t(problem.kind === "Service" ? "yaml.missingService" : "yaml.missingHint"),
      }
  }
}
