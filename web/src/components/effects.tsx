import type { Problem, Schemas } from "@/api/client"
import { FoldedRows, Sheet } from "@/components/section"
import { StatusDot } from "@/components/status"
import { useT } from "@/i18n"
import { kindName } from "@/i18n/kind-name"
import { effectsOf, verbOf } from "@/model/effects"
import type { Health } from "@/model/service"

const LIMIT = 5

const keyOf = (o: Schemas.AppliedObject) =>
  [o.verb, o.apiVersion, o.kind, o.namespace, o.name].join("/")

/** What an apply that stopped had done: the writes that stay, the one refused, and the one nobody
 * can tell about. Nothing when it had written nothing. */
export function Effects({ problem }: { problem: Problem }) {
  const t = useT()
  const effects = effectsOf(problem)
  if (!effects) return null
  const { done, refused, uncertain } = effects
  return (
    <section aria-label={t("effects.list")}>
      <Sheet>
        <FoldedRows items={done} limit={LIMIT} keyOf={keyOf}>
          {(object) => (
            <Row health="ok" object={object} said={t(`effects.done.${verbOf(object)}`)} />
          )}
        </FoldedRows>
        {refused ? (
          <Row health="fail" object={refused} said={t(`effects.refused.${verbOf(refused)}`)} />
        ) : null}
        {uncertain ? (
          <Row health="warn" object={uncertain} said={t(`effects.uncertain.${verbOf(uncertain)}`)}>
            {uncertain.uid ? undefined : t("effects.uncertainNext")}
          </Row>
        ) : null}
      </Sheet>
    </section>
  )
}

function Row({
  health,
  object,
  said,
  children,
}: {
  health: Health
  object: Schemas.AppliedObject
  said: string
  children?: string
}) {
  const t = useT()
  return (
    <div className="flex min-w-0 gap-3 px-5 py-2.5 type-body">
      <span className="flex h-5 shrink-0 items-center">
        <StatusDot health={health} />
      </span>
      <div className="flex min-w-0 flex-1 flex-col gap-1">
        <div className="flex flex-wrap items-baseline justify-between gap-x-4 gap-y-0.5">
          <p className="min-w-0 text-main">
            {kindName(t, object.kind)}{" "}
            <span className="font-mono text-xs break-all" translate="no">
              {[object.namespace, object.name].filter(Boolean).join("/")}
            </span>
          </p>
          <p className="text-secondary">{said}</p>
        </div>
        {children ? <p className="text-pretty text-secondary">{children}</p> : null}
      </div>
    </div>
  )
}
