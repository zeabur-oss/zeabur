import { useId, useState } from "react"
import { useQuery } from "@tanstack/react-query"
import { Button } from "@zeabur-oss/design-system/components/button"
import { Label } from "@zeabur-oss/design-system/components/label"
import { SectionHeader } from "@zeabur-oss/design-system/components/section-header"
import { Switch } from "@zeabur-oss/design-system/components/switch"
import PlusIcon from "~icons/ph/plus"
import TrashIcon from "~icons/ph/trash"

import { inspectImage } from "@/api/zeabur"
import type { Schemas } from "@/api/client"
import { creatableQuery, namespaceQuery, objectQuery, type ObjectAddress } from "@/api/queries"
import { useSettled } from "@/components/add/image-port"
import { FormField, TrimmedInput } from "@/components/form-field"
import { GateNote, gateOf, objectPermission } from "@/components/gate"
import { LoadingRows } from "@/components/page"
import { useHold } from "@/components/plan/draft"
import { Problem } from "@/components/problem"
import { RegistryLoginFields, useRegistrySecrets } from "@/components/registry-login"
import { useT } from "@/i18n"
import { addressOf } from "@/lib/objects"
import { imageOptions, imageProblem, rightsOf } from "@/model/image-service"
import {
  imageChanges,
  imageSettings,
  loginComplete,
  newLogin,
  registryOf,
  tagStart,
  type Images,
  type PullLogin,
} from "@/model/image-settings"
import type { Service } from "@/model/service"

type Props = { project: string; service: Service }

/** The image each container runs, and the registry logins the pod pulls them with. */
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
        <p className="type-meta text-muted-foreground">{t("images.unreadable")}</p>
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
  const { containers } = initial
  const [images, setImages] = useState(() =>
    Object.fromEntries(containers.map((c) => [c.name, c.image])),
  )
  const [logins, setLogins] = useState<PullLogin[]>(() =>
    initial.secrets.map((secret) => ({ secret })),
  )
  const { names, saved } = useRegistrySecrets(project)
  const workload = { kind: service.kind, name: service.name }
  const changes = disabled ? [] : imageChanges(workload, address, initial, images, logins, names)
  const loginsChanged = changes.some((c) => c.op === "edit")
  const complete = logins.every(loginComplete)
  const valid = Object.values(images).every((image) => !imageProblem(image))
  useHold(
    "images",
    changes.length > 0
      ? {
          changes,
          part: "images",
          blocked: !valid ? t("images.blocked") : !complete ? t("add.problem.registry") : undefined,
          scope: { ops: ["image"], workload },
        }
      : undefined,
  )
  return (
    <div className="flex flex-col gap-4 rounded-xl border border-v2-border bg-card p-5">
      {containers.map(({ name, image }) => (
        <ImageField
          key={name}
          project={project}
          label={containers.length > 1 ? name : t("add.field.image")}
          value={images[name] ?? image}
          logins={logins}
          check={complete && (loginsChanged || images[name] !== image)}
          disabled={disabled}
          onChange={(next) => setImages((all) => ({ ...all, [name]: next }))}
        />
      ))}
      <Logins
        project={project}
        initial={initial.secrets}
        value={logins}
        saved={saved}
        server={registryOf(Object.values(images)[0] ?? "")}
        disabled={disabled}
        onChange={setLogins}
      />
    </div>
  )
}

function ImageField({
  project,
  label,
  value,
  logins,
  check,
  disabled,
  onChange,
}: {
  project: string
  label: string
  value: string
  logins: readonly PullLogin[]
  check: boolean
  disabled: boolean
  onChange: (image: string) => void
}) {
  const t = useT()
  const problem = imageProblem(value)
  const access = useImageAccess(project, value, logins, check && !problem)
  return (
    <FormField
      label={label}
      disabled={disabled}
      errors={problem ? [t(`add.problem.image.${problem}`)] : []}
      hint={access ? <span role="status">{t(`images.${access}`)}</span> : undefined}
    >
      <TrimmedInput
        size="sm"
        mono
        value={value}
        autoComplete="off"
        spellCheck={false}
        disabled={disabled}
        // A new version is the usual edit, so the tag is ready to be typed over. The click that
        // gives focus places the caret after this event.
        onFocus={({ currentTarget: input }) =>
          requestAnimationFrame(() =>
            input.setSelectionRange(tagStart(input.value), input.value.length),
          )
        }
        onValue={onChange}
      />
    </FormField>
  )
}

/** The logins, as the pod's `imagePullSecrets`: a list all its containers share. */
function Logins({
  project,
  initial,
  value,
  saved,
  server,
  disabled,
  onChange,
}: {
  project: string
  initial: readonly string[]
  value: readonly PullLogin[]
  saved: readonly string[]
  server: string
  disabled: boolean
  onChange: (logins: PullLogin[]) => void
}) {
  const t = useT()
  const id = useId()
  const canCreate = imageOptions(rightsOf(useQuery(creatableQuery(project)).data)).secrets
  const used = value.flatMap((login) => ("secret" in login ? [login.secret] : []))
  const free = saved.filter((name) => !used.includes(name))
  const first = free[0]
  const next = canCreate ? newLogin(server) : first ? { secret: first } : undefined
  const on = value.length > 0
  const turnOn = () => {
    if (initial.length > 0) onChange(initial.map((secret) => ({ secret })))
    else if (next) onChange([next])
  }
  return (
    <div className="flex flex-col gap-3">
      <div className="flex items-center gap-2">
        <Switch
          id={id}
          size="sm"
          checked={on}
          disabled={disabled || (!on && !next && initial.length === 0)}
          onCheckedChange={(checked) => (checked ? turnOn() : onChange([]))}
        />
        <Label htmlFor={id}>{t("add.registry")}</Label>
      </div>
      {value.map((login, index) => (
        // Rows have no identity of their own: a login is what its fields say.
        <div key={index} className="flex items-start gap-2 sm:items-end">
          <RegistryLoginFields
            value={login}
            saved={saved.filter(
              (name) => !used.includes(name) || ("secret" in login && login.secret === name),
            )}
            canCreate={canCreate}
            server={server}
            disabled={disabled}
            onChange={(changed) => onChange(value.map((l, i) => (i === index ? changed : l)))}
          />
          {value.length > 1 ? (
            <Button
              variant="ghost"
              size="icon-sm"
              aria-label={t("registry.remove")}
              disabled={disabled}
              onClick={() => onChange(value.filter((_, i) => i !== index))}
            >
              <TrashIcon aria-hidden="true" />
            </Button>
          ) : null}
        </div>
      ))}
      {on && next ? (
        <Button
          variant="ghost"
          size="xs"
          className="-ml-2 self-start"
          disabled={disabled}
          onClick={() => onChange([...value, next])}
        >
          <PlusIcon aria-hidden="true" />
          {t("registry.add")}
        </Button>
      ) : null}
    </div>
  )
}

type Access = "busy" | "ok" | "missing" | "denied" | "failed"

/** Whether the registry gives the image to these logins, once they stop changing: each
 * login in turn, then none, since the image may be public. */
function useImageAccess(
  project: string,
  image: string,
  logins: readonly PullLogin[],
  enabled: boolean,
): Access | undefined {
  const requests: Schemas.InspectRequest[] = [
    ...logins.map((login) =>
      "secret" in login ? { image, pullSecret: login.secret } : { image, registry: login },
    ),
    { image },
  ]
  const key = JSON.stringify(requests)
  const settled = useSettled(key)
  const query = useQuery({
    queryKey: ["project", project, "image-access", settled],
    queryFn: ({ signal }) =>
      firstAccess(project, JSON.parse(settled) as Schemas.InspectRequest[], signal),
    enabled: enabled && settled === key,
    retry: false,
  })
  if (!enabled) return undefined
  if (settled !== key || query.isPending) return "busy"
  return query.data ?? "failed"
}

async function firstAccess(
  project: string,
  requests: readonly Schemas.InspectRequest[],
  signal: AbortSignal,
): Promise<Access> {
  for (const request of requests) {
    const { unreadable } = await inspectImage(project, request, { signal })
    if (!unreadable) return "ok"
    if (unreadable === "not-found") return "missing"
    if (unreadable !== "credentials" && unreadable !== "unauthorized") return "failed"
  }
  return "denied"
}
