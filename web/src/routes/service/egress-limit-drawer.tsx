import { useState } from "react"

import { FormField } from "@/components/form-field"
import { PlanDrawer, ReviewFooter, ReviewForm } from "@/components/plan/plan-drawer"
import { usePlanStep } from "@/components/plan/planner"
import { useT } from "@/i18n"
import {
  badAddresses,
  egressChange,
  isUnchanged,
  problemOf,
  splitAddresses,
} from "@/model/ip-limits"
import type { Service } from "@/model/service"
import { Label } from "@zeabur-oss/design-system/components/label"
import { Switch } from "@zeabur-oss/design-system/components/switch"
import { Textarea } from "@zeabur-oss/design-system/components/textarea"

/** Limit which addresses a service's pods may connect to. `was` holds Zeabur's limit now. */
export default function EgressLimitDrawer({
  project,
  service,
  was,
  onClose,
}: {
  project: string
  service: Service
  was?: string[]
  onClose: () => void
}) {
  const t = useT()
  const step = usePlanStep(project, onClose)
  const before = { on: was !== undefined, cidrs: was ?? [] }
  const [on, setOn] = useState(before.on)
  const [text, setText] = useState(before.cidrs.join("\n"))
  const [tried, setTried] = useState(false)
  const cidrs = splitAddresses(text)
  const problem = problemOf("out", on, cidrs)
  const unchanged = isUnchanged(before, on, cidrs)
  const review = (yaml?: boolean) => {
    setTried(true)
    if (problem || unchanged) return
    const workload = { kind: service.kind, name: service.name }
    step.plan({
      title: t("ip.planOut", service.name),
      service: workload,
      changes: [egressChange(workload, on, cidrs)],
      yaml,
    })
  }
  return (
    <PlanDrawer
      step={step}
      onClose={onClose}
      title={t("ip.out.drawer", service.name)}
      description={t("ip.out.note")}
      footer={
        <ReviewFooter
          onCancel={onClose}
          onReview={review}
          yaml
          label={t("action.save")}
          note={tried && unchanged ? t("ip.nothing") : undefined}
        />
      }
    >
      <ReviewForm onReview={review}>
        <div className="flex items-center gap-2">
          <Switch id="ip-on" size="sm" checked={on} onCheckedChange={setOn} />
          <Label htmlFor="ip-on">{t("ip.out.switch")}</Label>
        </div>
        {on ? (
          <FormField
            label={t("ip.addresses")}
            hint={t("ip.out.hint")}
            errors={tried && problem ? [t("ip.bad", badAddresses(cidrs).join(", "))] : []}
          >
            <Textarea
              mono
              rows={5}
              value={text}
              placeholder={"203.0.113.0/24\n198.51.100.7"}
              spellCheck={false}
              onChange={(event) => setText(event.target.value)}
            />
          </FormField>
        ) : null}
      </ReviewForm>
    </PlanDrawer>
  )
}
