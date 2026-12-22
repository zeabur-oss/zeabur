import { useState } from "react"
import { useQuery } from "@tanstack/react-query"
import { Button } from "@zeabur-oss/design-system/components/button"
import { SectionHeader } from "@zeabur-oss/design-system/components/section-header"

import { namespaceQuery, objectQuery, type ObjectAddress } from "@/api/queries"
import { FormField, TrimmedInput } from "@/components/form-field"
import { GateNote, gateOf, objectPermission } from "@/components/gate"
import { LoadingRows } from "@/components/page"
import { usePlanner } from "@/components/plan/planner"
import { Problem } from "@/components/problem"
import { useT } from "@/i18n"
import { addressOf } from "@/lib/objects"
import { imageProblem } from "@/model/image-service"
import { imageChanges, imageSettings, secretNames, type Images } from "@/model/image-settings"
import type { Service } from "@/model/service"

type Props = { project: string; service: Service }

export function ImageSection({ project, service }: Props) {
  const address = addressOf(service.kind, service.name)
  return address ? <ImageObject project={project} service={service} address={address} /> : null
}

function ImageObject({ project, service, address }: Props & { address: ObjectAddress }) {
  const t = useT()
  const object = useQuery(objectQuery(project, address))
  const readOnly = useQuery(namespaceQuery(project)).data?.readOnly
  if (object.isPending) return <LoadingRows label={t("common.loading")} rows={2} />
  if (object.isError) return <Problem error={object.error} />
  const gate = gateOf("changeObject", objectPermission(readOnly, object.data.canEdit), "project")
  const managed = service.provenance.tool || object.data.provenance.tool
  const initial = imageSettings(object.data.yaml, service.kind)
  return (
    <section aria-labelledby="images-title" className="flex flex-col gap-3">
      <SectionHeader id="images-title" title={t("part.images")} />
      {managed ? (
        <p className="type-meta text-muted-foreground">{t("common.managedByDetail", managed)}</p>
      ) : (
        <GateNote gate={gate} />
      )}
      {initial ? (
        <ImageForm
          key={JSON.stringify(initial)}
          project={project}
          service={service}
          address={address}
          initial={initial}
          disabled={!!managed || !gate.open}
        />
      ) : (
        <p>{t("images.unreadable")}</p>
      )}
    </section>
  )
}

function ImageForm({
  project,
  service,
  address,
  initial,
  disabled,
}: Props & { address: ObjectAddress; initial: Images; disabled: boolean }) {
  const t = useT()
  const planner = usePlanner(project)
  const [containers, setContainers] = useState(initial.containers)
  const [text, setText] = useState(initial.secrets.join(", "))
  const secrets = secretNames(text)
  const workload = { kind: service.kind, name: service.name }
  const changes = secrets ? imageChanges(workload, address, initial, { containers, secrets }) : []
  return (
    <>
      {containers.map(({ name, image }) => {
        const problem = imageProblem(image)
        return (
          <FormField
            key={name}
            label={t("images.container", name)}
            disabled={disabled}
            errors={problem ? [t(`add.problem.image.${problem}`)] : []}
          >
            <TrimmedInput
              value={image}
              onValue={(value) =>
                setContainers(containers.map((c) => (c.name === name ? { ...c, image: value } : c)))
              }
              disabled={disabled}
            />
          </FormField>
        )
      })}
      <FormField
        label={t("images.secrets")}
        hint={t("images.hint")}
        disabled={disabled}
        errors={secrets ? [] : [t("images.invalid")]}
      >
        <TrimmedInput
          value={text}
          onValue={setText}
          disabled={disabled}
          placeholder="web-registry, ghcr"
        />
      </FormField>
      <Button
        className="self-start"
        size="sm"
        disabled={disabled || !changes.length || containers.some((c) => imageProblem(c.image))}
        onClick={() => planner.plan({ title: t("part.images"), changes, service: workload })}
      >
        {t("images.review")}
      </Button>
      {planner.dialog}
    </>
  )
}
