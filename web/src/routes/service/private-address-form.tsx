import { useQuery } from "@tanstack/react-query"
import { useState } from "react"

import type { Schemas } from "@/api/client"
import { buildsQuery } from "@/api/queries/deployments"
import { creatableQuery } from "@/api/queries/objects"
import * as zeabur from "@/api/zeabur"
import { FormField, TrimmedInput } from "@/components/form-field"
import { gateOf, type Gate } from "@/components/gate"
import { usePlanner, type PlanAsk } from "@/components/plan/planner"
import { Problem } from "@/components/problem"
import { useT } from "@/i18n"
import { rightsOf } from "@/model/image-service"
import { exposureOf, imagePorts, isPort, likelyPort } from "@/model/private-address"
import type { Service } from "@/model/service"
import { Managed } from "@/routes/service/managed"
import { Button } from "@zeabur-oss/design-system/components/button"
import { Checkbox } from "@zeabur-oss/design-system/components/checkbox"
import { Label } from "@zeabur-oss/design-system/components/label"

function DomainOffer({ checked, onChange }: { checked: boolean; onChange: (on: boolean) => void }) {
  const t = useT()
  return (
    <div className="flex items-center gap-2">
      <Checkbox
        id="net-private-domain"
        checked={checked}
        onCheckedChange={(on) => onChange(on === true)}
      />
      <Label htmlFor="net-private-domain">{t("net.alsoDomain")}</Label>
    </div>
  )
}

/** A Service for a workload with none, planned as a Create. */
export function PrivateAddressForm(props: PrivateAddressProps) {
  const t = useT()
  const exposure = exposureOf(props.service)
  if (exposure.can) return <PrivateAddressFields {...props} />
  return exposure.why === "expressions" ? (
    <p className="mt-2 type-meta text-muted-foreground">{t("net.privateExpressions")}</p>
  ) : null
}

type PrivateAddressProps = {
  project: string
  service: Service
  managed?: string
  /** Offer to go on to add a domain once it has the address. */
  offerDomain: boolean
  /** Called once applied, when the person asked to go on to add a domain. */
  onDomain: () => void
}

function privateNote(t: ReturnType<typeof useT>, note: Schemas.DraftNote): string {
  switch (note.type) {
    case "privateAddress":
      return t("net.privateWillBe", note.address)
    case "otherPorts":
      return t("net.privateAlso", t("common.list", note.ports))
  }
}

function privateAsk(t: ReturnType<typeof useT>, service: Service, draft: Schemas.Draft): PlanAsk {
  return {
    title: t("title.addPrivate", service.name),
    service: { kind: service.kind, name: service.name },
    changes: draft.changes,
    notes: draft.notes.map((note) => privateNote(t, note)),
  }
}

function ImagePortOffer({
  project,
  service,
  managed,
  gate,
  onPick,
}: {
  project: string
  service: Service
  managed?: string
  gate: Gate
  onPick: (port: number) => void
}) {
  const t = useT()
  const builds = useQuery(buildsQuery(project)).data?.builds
  const ports = imagePorts(service, builds ?? [])
  if (ports.length === 0) return null
  return (
    <div className="mt-3 flex w-full flex-wrap items-center gap-x-3 gap-y-1.5">
      <span className="type-meta text-muted-foreground">
        {t("net.imageDeclares", ports.length, t("common.list", ports.map(String)))}
      </span>
      {ports.map((p) => (
        <Managed key={p} tool={managed} gate={gate}>
          <Button
            variant="outline"
            size="xs"
            disabled={managed !== undefined}
            onClick={() => onPick(p)}
          >
            {t("net.addImagePort", p)}
          </Button>
        </Managed>
      ))}
    </div>
  )
}

function PrivateAddressFields({
  project,
  service,
  managed,
  offerDomain,
  onDomain,
}: PrivateAddressProps) {
  const t = useT()
  const [port, setPort] = useState(() => String(likelyPort(service) ?? ""))
  const [domain, setDomain] = useState(false)
  const planner = usePlanner(project, () => {
    if (offerDomain && domain) onDomain()
  })
  const creatable = useQuery(creatableQuery(project)).data
  const gate = gateOf("createServices", rightsOf(creatable)("", "services"), "project")
  const number = Number(port)
  const valid = port.trim() !== "" && isPort(number)
  const [failure, setFailure] = useState<unknown>(undefined)
  const review = (chosen: number) => {
    setFailure(undefined)
    void zeabur
      .getPrivateAddress(project, service.kind, service.name, { port: chosen })
      .then((answer) => planner.plan(privateAsk(t, service, answer)))
      .catch(setFailure)
  }
  return (
    <>
      <ImagePortOffer
        project={project}
        service={service}
        managed={managed}
        gate={gate}
        onPick={review}
      />
      <form
        className="mt-3 flex w-full flex-col gap-3"
        onSubmit={(event) => {
          event.preventDefault()
          if (valid) review(number)
        }}
      >
        <div className="flex flex-wrap items-end gap-2">
          <FormField label={t("net.privatePort")} className="w-28">
            <TrimmedInput
              size="sm"
              mono
              inputMode="numeric"
              placeholder="8080"
              value={port}
              onValue={setPort}
            />
          </FormField>
          <Managed tool={managed} gate={gate}>
            <Button type="submit" size="xs" disabled={!valid || managed !== undefined}>
              {t("net.addPrivate")}
            </Button>
          </Managed>
        </div>
        <p className="type-meta text-muted-foreground">{t("net.privatePortHint")}</p>
        {failure ? <Problem error={failure} /> : null}
        {offerDomain ? <DomainOffer checked={domain} onChange={setDomain} /> : null}
      </form>
      {planner.dialog}
    </>
  )
}
