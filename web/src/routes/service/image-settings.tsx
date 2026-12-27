import { useState } from "react"
import { useQuery } from "@tanstack/react-query"
import { Button } from "@zeabur-oss/design-system/components/button"
import PlusIcon from "~icons/ph/plus"
import TrashIcon from "~icons/ph/trash"

import { inspectImage } from "@/api/zeabur"
import { isUnread, type Schemas } from "@/api/client"
import { creatableQuery, objectQuery, type ObjectAddress } from "@/api/queries"
import { useSettled } from "@/components/add/image-port"
import { TrimmedInput } from "@/components/form-field"
import { saidEdit, useHold, type SaidEdit } from "@/components/plan/draft"
import { useEdit } from "@/components/plan/use-edit"
import { Problem } from "@/components/problem"
import { RegistryLoginFields, useRegistrySecrets } from "@/components/registry-login"
import { useT, type Translate } from "@/i18n"
import { addressOf } from "@/lib/objects"
import { imageOptions, imageProblem, rightsOf } from "@/model/image-service"
import {
  imageChanges,
  imageSettings,
  joinImage,
  loginComplete,
  newLogin,
  registryOf,
  splitImage,
  typedAfter,
  type Images,
  type PullLogin,
} from "@/model/image-settings"
import type { Service } from "@/model/service"
import {
  ReadOnlySettings,
  SettingButton,
  SettingDrawer,
  SettingRow,
  useReadOnly,
} from "@/components/setting-rows"

type Props = { project: string; service: Service }

/** The image and version each container runs, and the registry logins the pod pulls them with. */
export function ImageRows({ project, service }: Props) {
  const address = addressOf(service.kind, service.name)
  return address ? <ImageObject project={project} service={service} address={address} /> : null
}

function ImageObject({ project, service, address }: Props & { address: ObjectAddress }) {
  const t = useT()
  const object = useQuery(objectQuery(project, address))
  const readOnly = useReadOnly()
  if (object.isPending)
    return <SettingRow label={t("add.field.image")} hint={t("common.loading")} />
  if (isUnread(object))
    return (
      <div className="px-5 py-4">
        <Problem error={object.error} />
      </div>
    )
  const initial = imageSettings(object.data.yaml, service.kind)
  if (!initial) return <SettingRow label={t("add.field.image")} hint={t("images.unreadable")} />
  // Another tool may own the workload's own object, or the person's right to change it be refused.
  const closed = object.data.canEdit?.denied === true || !!object.data.provenance.tool
  return (
    <ReadOnlySettings value={readOnly || closed}>
      <ImageForm project={project} service={service} address={address} initial={initial} />
    </ReadOnlySettings>
  )
}

function ImageForm({
  project,
  service,
  address,
  initial,
}: Props & { address: ObjectAddress; initial: Images }) {
  const t = useT()
  const readOnly = useReadOnly()
  const { containers } = initial
  // Only the images typed here; the others follow the cluster.
  const [typed, setTyped] = useState<Readonly<Record<string, string>>>({})
  const images = Object.fromEntries(containers.map((c) => [c.name, typed[c.name] ?? c.image]))
  const pulls = useEdit<readonly PullLogin[]>(initial.secrets.map((secret) => ({ secret })))
  const logins = pulls.value
  const { names, saved } = useRegistrySecrets(project)
  const workload = { kind: service.kind, name: service.name }
  const changes = readOnly ? [] : imageChanges(workload, address, initial, images, logins, names)
  const loginsChanged = changes.some((c) => c.op === "edit")
  const valid = Object.values(images).every((image) => !imageProblem(image))
  useHold(
    "images",
    changes.length > 0
      ? {
          changes,
          part: "images",
          said: [
            ...containers.flatMap(({ name, image }) =>
              imageSaid(t, image, images[name] ?? image, containers.length > 1 ? name : undefined),
            ),
            ...(loginsChanged ? [loginsSaid(t, logins)] : []),
          ],
          blocked: valid ? undefined : t("images.blocked"),
          scope: { ops: ["image"], workload },
          applied: () => {
            setTyped((now) => typedAfter(now, images))
            pulls.applied()
          },
        }
      : undefined,
  )
  return (
    <>
      {containers.map(({ name, image }) => (
        <ImageFields
          key={name}
          project={project}
          container={containers.length > 1 ? name : undefined}
          value={images[name] ?? image}
          logins={logins}
          check={!readOnly && (loginsChanged || images[name] !== image)}
          onChange={(next) => setTyped((now) => ({ ...now, [name]: next }))}
        />
      ))}
      <LoginRow
        project={project}
        value={logins}
        saved={saved}
        server={registryOf(Object.values(images)[0] ?? "")}
        onChange={pulls.set}
      />
    </>
  )
}

const loginsSaid = (t: Translate, logins: readonly PullLogin[]): SaidEdit =>
  logins.length === 0
    ? { name: t("images.removeLogin") }
    : { name: t("images.private"), value: t("common.list", logins.map(loginName)) }

/** An image's edit in words: its name, its version or both. */
function imageSaid(t: Translate, before: string, after: string, container?: string): SaidEdit[] {
  const [was, now] = [splitImage(before), splitImage(after)]
  const label = (name: string) => (container ? `${container} ${name}` : name)
  return [
    was.name !== now.name && saidEdit(label(t("add.field.image")), was.name, now.name),
    was.version !== now.version &&
      saidEdit(label(t("images.version")), was.version || "latest", now.version || "latest"),
  ].filter((words) => words !== false)
}

function ImageFields({
  project,
  container,
  value,
  logins,
  check,
  onChange,
}: {
  project: string
  container?: string
  value: string
  logins: readonly PullLogin[]
  check: boolean
  onChange: (image: string) => void
}) {
  const t = useT()
  // As typed: an image with its own tag keeps it in this field until the field is left.
  const [typing, setTyping] = useState<ReturnType<typeof splitImage>>()
  const parts =
    typing && joinImage(typing.name, typing.version) === value ? typing : splitImage(value)
  const { name, version } = parts
  const problem = imageProblem(value)
  const access = useImageAccess(project, value, logins, check && !problem)
  const digest = version.startsWith("sha256:")
  const type = (patch: Partial<typeof parts>) => {
    const next = { ...parts, ...patch }
    setTyping(next)
    onChange(joinImage(next.name, next.version))
  }
  const named = (label: string) => (container ? `${label} ${container}` : label)
  return (
    <>
      <SettingRow
        label={t("add.field.image")}
        container={container}
        error={problem ? t(`add.problem.image.${problem}`) : undefined}
        value={<span className="type-mono">{name}</span>}
      >
        <TrimmedInput
          size="sm"
          mono
          className="w-full sm:w-80"
          aria-label={named(t("add.field.image"))}
          aria-invalid={problem !== undefined}
          value={name}
          autoComplete="off"
          spellCheck={false}
          onBlur={() => setTyping(undefined)}
          onValue={(next) => type({ name: next })}
        />
      </SettingRow>
      <SettingRow
        label={t("images.version")}
        container={container}
        hint={
          access ? (
            <span role="status">{t(`images.${access}`)}</span>
          ) : digest ? (
            t("images.digestHint")
          ) : (
            t("images.versionHint")
          )
        }
        value={<span className="type-mono">{version || "latest"}</span>}
      >
        <TrimmedInput
          size="sm"
          mono
          className={digest ? "w-full sm:w-80" : "w-full sm:w-40"}
          aria-label={named(t("images.version"))}
          value={version}
          placeholder="latest"
          autoComplete="off"
          spellCheck={false}
          onValue={(next) => type({ version: next })}
        />
      </SettingRow>
    </>
  )
}

const loginName = (login: PullLogin) => ("secret" in login ? login.secret : login.server)

/** The logins, as the pod's `imagePullSecrets`: a list all its containers share. */
function LoginRow({
  project,
  value,
  saved,
  server,
  onChange,
}: {
  project: string
  value: readonly PullLogin[]
  saved: readonly string[]
  server: string
  onChange: (logins: PullLogin[]) => void
}) {
  const t = useT()
  const [open, setOpen] = useState(false)
  const canCreate = imageOptions(rightsOf(useQuery(creatableQuery(project)).data)).secrets
  const none = value.length === 0
  return (
    <SettingRow
      label={t("images.private")}
      hint={none ? t("images.noLogin") : t("images.logins", t("common.list", value.map(loginName)))}
    >
      <div className="flex gap-2">
        {none ? null : (
          <Button variant="ghost" size="sm" onClick={() => onChange([])}>
            {t("images.removeLogin")}
          </Button>
        )}
        {none && !canCreate && saved.length === 0 ? null : (
          <SettingButton onClick={() => setOpen(true)}>
            {t(none ? "images.addLogin" : "images.editLogin")}
          </SettingButton>
        )}
      </div>
      {open ? (
        <LoginDrawer
          value={value}
          saved={saved}
          server={server}
          canCreate={canCreate}
          onSave={onChange}
          onClose={() => setOpen(false)}
        />
      ) : null}
    </SettingRow>
  )
}

function LoginDrawer({
  value,
  saved,
  server,
  canCreate,
  onSave,
  onClose,
}: {
  value: readonly PullLogin[]
  saved: readonly string[]
  server: string
  canCreate: boolean
  onSave: (logins: PullLogin[]) => void
  onClose: () => void
}) {
  const t = useT()
  const nextLogin = (logins: readonly PullLogin[]): PullLogin | undefined => {
    if (canCreate) return newLogin(server)
    const free = saved.find((name) => !logins.some((l) => "secret" in l && l.secret === name))
    return free === undefined ? undefined : { secret: free }
  }
  const first = value.length > 0 ? undefined : nextLogin([])
  return (
    <SettingDrawer
      title={t("images.private")}
      description={t("images.privateHint")}
      initial={{ logins: first ? [first] : value }}
      invalid={({ logins }) => !logins.every(loginComplete)}
      onSave={({ logins }) => onSave([...logins])}
      onClose={onClose}
    >
      {({ logins }, set, tried) => {
        const used = logins.flatMap((login) => ("secret" in login ? [login.secret] : []))
        const next = nextLogin(logins)
        return (
          <>
            {logins.map((login, index) => (
              // Rows have no identity of their own: a login is what its fields say.
              <div key={index} className="flex items-start gap-2">
                <RegistryLoginFields
                  value={login}
                  saved={saved.filter(
                    (name) => !used.includes(name) || ("secret" in login && login.secret === name),
                  )}
                  canCreate={canCreate}
                  server={server}
                  tried={tried}
                  onChange={(changed) =>
                    set({ logins: logins.map((l, i) => (i === index ? changed : l)) })
                  }
                />
                {logins.length > 1 ? (
                  <Button
                    variant="ghost"
                    size="icon-sm"
                    aria-label={t("registry.remove")}
                    onClick={() => set({ logins: logins.filter((_, i) => i !== index) })}
                  >
                    <TrashIcon aria-hidden="true" />
                  </Button>
                ) : null}
              </div>
            ))}
            {next ? (
              <Button
                variant="ghost"
                size="xs"
                className="-ml-2 self-start"
                onClick={() => set({ logins: [...logins, next] })}
              >
                <PlusIcon aria-hidden="true" />
                {t("registry.add")}
              </Button>
            ) : null}
          </>
        )
      }}
    </SettingDrawer>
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
