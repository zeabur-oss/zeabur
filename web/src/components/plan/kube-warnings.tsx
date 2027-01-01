import CaretRightIcon from "~icons/ph/caret-right"

import type { Schemas } from "@/api/client"
import { bounded } from "@/components/plan/groups"
import { StatusDot } from "@/components/status"
import { useT, type Translate } from "@/i18n"
import { kindName } from "@/i18n/kind-name"
import type { Health } from "@/model/service"
import {
  Collapsible,
  CollapsibleContent,
  CollapsibleTrigger,
} from "@zeabur-oss/design-system/components/collapsible"

type Level = Schemas.PodSecurityLevel

/** One write and what kube-apiserver warned about it. */
export interface Warned {
  kind: string
  name: string
  warnings?: string[]
  /** The write changes nothing Pod Security reads, so the object was at the same level before. */
  sameSecurity?: boolean
}

export interface KubeNote {
  text: string
  health: Health
  /** Kubernetes's own words. */
  raw: string[]
  /** The sentence cannot tell what the warning means, so its words are in view. */
  open: boolean
}

/** Pod Security admission's words: `would violate PodSecurity "restricted:latest": …`. */
const violation = /^would violate PodSecurity "(baseline|restricted):/

/** Fields the Pod Security Standards do not read
 * (https://kubernetes.io/docs/concepts/security/pod-security-standards/). */
const outsideSecurity =
  /^(metadata\.|spec\.replicas$|spec\.(jobTemplate\.spec\.)?template\.(metadata\.annotations\..*restartedAt$|spec\.(initContainers|containers)\[name=[^\]]+\]\.(image|imagePullPolicy|env|envFrom|resources|command|args)\b))/

export const warnedObject = (object: Schemas.PlannedObject): Warned => ({
  kind: object.target.kind,
  name: object.target.name,
  warnings: object.warnings,
  sameSecurity: object.before != null && object.changes.every((c) => outsideSecurity.test(c.path)),
})

const order: readonly Level[] = ["privileged", "baseline", "restricted"]

/** Each warning once, in a sentence, with the objects it is about. `enforced` is the level the
 * project holds pods to, when known. */
export function kubeNotes(t: Translate, objects: readonly Warned[], enforced?: Level): KubeNote[] {
  const groups = new Map<string, { level?: Level; about: Warned[]; raw: string[] }>()
  for (const object of objects)
    for (const warning of object.warnings ?? []) {
      const level = violation.exec(warning)?.[1] as Level | undefined
      const key = level ?? warning
      const group = groups.get(key) ?? { level, about: [], raw: [] }
      groups.set(key, group)
      group.about.push(object)
      group.raw.push(warning)
    }
  return [...groups.values()].map(({ level, about, raw }): KubeNote => {
    const labelled = about.length > 1 ? about.map((o, i) => `${o.kind}/${o.name}: ${raw[i]}`) : raw
    if (!level) {
      const names = [...new Set(about.map((o) => `${kindName(t, o.kind)} ${o.name}`))]
      return {
        text: t("plan.kubeWarning", bounded(t, names).text),
        health: "warn",
        raw: labelled,
        open: true,
      }
    }
    const names = [...new Set(about.map((o) => o.name))]
    const before = about.every((o) => o.sameSecurity)
    const refused = enforced !== undefined && order.indexOf(enforced) >= order.indexOf(level)
    return {
      text: t("common.sentences", [
        t("warn.podSecurity", bounded(t, names).text, names.length, profile(t, level), before),
        enforced === undefined
          ? undefined
          : refused
            ? t("warn.podSecurityRefused", profile(t, enforced))
            : t("warn.podSecurityAllowed"),
      ]),
      health: refused ? "fail" : before ? "idle" : "warn",
      raw: labelled,
      open: false,
    }
  })
}

const profile = (t: Translate, level: Level) =>
  t(level === "restricted" ? "security.profile.restricted" : "security.profile.baseline")

/** Kubernetes's warnings as list items: what each means, and its own words on demand. */
export function KubeWarnings({
  objects,
  enforced,
}: {
  objects: readonly Warned[]
  enforced?: Level
}) {
  const t = useT()
  return kubeNotes(t, objects, enforced).map((note) => (
    <li key={note.text + note.raw[0]} className="flex items-start gap-2 text-sm">
      <StatusDot health={note.health} className="mt-1.5" />
      <Collapsible defaultOpen={note.open} className="min-w-0">
        <p>{note.text}</p>
        <CollapsibleTrigger variant="disclosure" className="mt-1">
          <CaretRightIcon aria-hidden="true" />
          {t("plan.kubeWarnings")}
        </CollapsibleTrigger>
        <CollapsibleContent>
          <div className="flex flex-col gap-1 pt-1 font-mono text-xs" lang="en" translate="no">
            {note.raw.map((text) => (
              <p key={text} className="break-words">
                {text}
              </p>
            ))}
          </div>
        </CollapsibleContent>
      </Collapsible>
    </li>
  ))
}
