import { ListRow } from "@zeabur-oss/design-system/components/list-row"
import { Card } from "@zeabur-oss/design-system/components/card"
import { FoldedRows } from "@/components/folded"
import type { Problem, Schemas } from "@/api/client"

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
      <Card>
        <FoldedRows items={done} limit={LIMIT} keyOf={keyOf}>
          {(object) => (
            <Row as="li" health="ok" object={object} said={t(`effects.done.${verbOf(object)}`)} />
          )}
        </FoldedRows>
        {refused ? (
          <Row health="fail" object={refused} said={t(`effects.refused.${verbOf(refused)}`)} />
        ) : null}
        {uncertain ? (
          <Row health="warn" object={uncertain} said={t(`effects.uncertain.${verbOf(uncertain)}`)}>
            {t("effects.uncertainNext")}
          </Row>
        ) : null}
      </Card>
    </section>
  )
}

function Row({
  as = "div",
  health,
  object,
  said,
  children,
}: {
  as?: "div" | "li"
  health: Health
  object: Schemas.AppliedObject
  said: string
  children?: string
}) {
  const t = useT()
  return (
    <ListRow
      as={as}
      leading={<StatusDot health={health} />}
      title={
        <div className="flex flex-wrap items-baseline justify-between gap-x-4">
          <span>
            {kindName(t, object.kind)}{" "}
            <span className="font-mono text-xs break-all" translate="no">
              {[object.namespace, object.name].filter(Boolean).join("/")}
            </span>
          </span>
          <span className="font-normal text-secondary">{said}</span>
        </div>
      }
      description={children}
    />
  )
}
