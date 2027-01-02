// The keys of an object store for tools outside Zeabur: what each reaches, its values, making one
// and revoking one.
import { Link } from "@tanstack/react-router"
import { useState } from "react"
import DotsThreeIcon from "~icons/ph/dots-three"
import PlusIcon from "~icons/ph/plus"

import { EmptyLine } from "@/components/empty-page"
import { FormField, NameField } from "@/components/form-field"
import { useGate } from "@/components/gate"
import { Group, GroupAction } from "@/components/group"
import { PlanDrawer, ReviewFooter, ReviewForm } from "@/components/plan/plan-drawer"
import { usePlanner, usePlanStep } from "@/components/plan/planner"
import { UnreadKinds } from "@/components/refused"
import { StatusPill } from "@/components/status"
import { CardRow, CardRows } from "@/components/store-detail"
import { useT, type Translate } from "@/i18n"
import { objectKey } from "@/lib/objects"
import {
  createKey,
  deletion,
  keyAddress,
  keyGrants,
  keyProblem,
  keyUid,
  keysUnread,
  revokedOutside,
  scopedKeys,
  type AccessKey,
  type BucketAccess,
  type ObjectStorage,
} from "@/model/object-storage"
import { Credentials } from "@/routes/object-storage/credentials"
import { Badge } from "@zeabur-oss/design-system/components/badge"
import { Button } from "@zeabur-oss/design-system/components/button"
import { Menu, MenuContent, MenuItem, MenuTrigger } from "@zeabur-oss/design-system/components/menu"
import { Select } from "@zeabur-oss/design-system/components/select"

/** The store's endpoint with a key's Secret; none until the gateway's address is known, or when
 * the Secret is in another namespace. */
function keyConnection(store: ObjectStorage, key: AccessKey): ObjectStorage["connection"] {
  if (!store.connection || !key.secret) return undefined
  return {
    ...store.connection,
    secretName: key.secret,
    usernameKey: key.idField,
    passwordKey: key.secretField,
  }
}

export function Keys({ project, store }: { project: string; store: ObjectStorage }) {
  const t = useT()
  const { open } = useGate(project, "changeObjectStorage")
  const planner = usePlanner(project)
  const [adding, setAdding] = useState(false)
  const keys = scopedKeys(store)
  const unread = keysUnread(store)
  const revoke = (key: AccessKey) => {
    const { name } = key
    const others = revokedOutside(key)
    planner.plan({
      title: t("s3.revokeKey", name),
      changes: [deletion(keyAddress(name), keyUid(key))],
      summary: {
        lines: [t("s3.revokeNote", name)],
        action: t("s3.revoke"),
        rows: others.length > 0 ? [{ title: t("s3.revokeOthers", t("common.list", others)) }] : [],
      },
    })
  }
  return (
    <Group
      id="s3-keys"
      title={t("s3.keys")}
      action={
        open ? (
          <GroupAction onClick={() => setAdding(true)}>
            <PlusIcon aria-hidden="true" className="size-3.5" />
            {t("s3.newKey")}
          </GroupAction>
        ) : null
      }
    >
      {unread.length > 0 ? (
        <div className="p-4">
          <UnreadKinds errors={unread} />
        </div>
      ) : null}
      {keys.length === 0 ? (
        unread.length > 0 ? null : (
          <EmptyLine>{t("s3.keysEmpty")}</EmptyLine>
        )
      ) : (
        <ul className="divide-y divide-main">
          {keys.map((key) => (
            <KeyRow
              key={key.name}
              project={project}
              store={store}
              accessKey={key}
              onRevoke={open ? revoke : undefined}
            />
          ))}
        </ul>
      )}
      {adding ? (
        <NewKeyDrawer project={project} store={store} onClose={() => setAdding(false)} />
      ) : null}
      {planner.dialog}
    </Group>
  )
}

function KeyRow({
  project,
  store,
  accessKey,
  onRevoke,
}: {
  project: string
  store: ObjectStorage
  accessKey: AccessKey
  /** Left out for a person who may not. */
  onRevoke?: (key: AccessKey) => void
}) {
  const t = useT()
  const [open, setOpen] = useState(false)
  const { name, revocation } = accessKey
  const connection = keyConnection(store, accessKey)
  return (
    <li className="flex min-w-0 flex-col">
      <div className="flex min-h-14 min-w-0 flex-wrap items-center gap-x-3 gap-y-2 px-4 py-2.5">
        <div className="flex min-w-0 flex-1 basis-48 flex-col gap-1">
          <span className="type-mono font-medium wrap-anywhere text-main" translate="no">
            {name}
          </span>
          <KeyAccess project={project} accessKey={accessKey} />
        </div>
        <div className="flex shrink-0 items-center gap-1">
          <KeyPhase phase={accessKey.phase} />
          {connection ? (
            <Button variant="ghost" size="sm" aria-expanded={open} onClick={() => setOpen(!open)}>
              {t(open ? "s3.keyHide" : "s3.keyShow")}
            </Button>
          ) : null}
          {revocation.type === "deletes" && onRevoke ? (
            <Menu>
              <MenuTrigger
                render={
                  <Button
                    variant="ghost"
                    size="icon-sm"
                    aria-label={t("connect.actionsFor", name)}
                  />
                }
              >
                <DotsThreeIcon aria-hidden="true" />
              </MenuTrigger>
              <MenuContent align="end">
                <MenuItem onClick={() => onRevoke(accessKey)}>{t("s3.revoke")}</MenuItem>
              </MenuContent>
            </Menu>
          ) : null}
        </div>
      </div>
      {open && connection ? (
        <div className="border-t border-main">
          <Credentials project={project} connection={connection} accessKey={accessKey.id} />
        </div>
      ) : null}
    </li>
  )
}

/** Why a key cannot be revoked here; none when it can. */
function keptWords(t: Translate, revocation: AccessKey["revocation"]): string | undefined {
  switch (revocation.type) {
    case "deletes":
      return undefined
    case "shared":
      return t("s3.keyShared", revocation.by)
    case "retained":
    case "unread":
      return t(`s3.key.${revocation.type}`)
  }
}

function KeyPhase({ phase }: { phase: AccessKey["phase"] }) {
  if (!phase || phase === "Ready") return null
  return (
    <StatusPill health={phase === "Failed" ? "fail" : "progress"} size="sm">
      {phase}
    </StatusPill>
  )
}

function NewKeyDrawer({
  project,
  store,
  onClose,
}: {
  project: string
  store: ObjectStorage
  onClose: () => void
}) {
  const t = useT()
  const [name, setName] = useState("")
  const [grants, setGrants] = useState<Record<string, BucketAccess>>({})
  const [tried, setTried] = useState(false)
  const step = usePlanStep(project, onClose)
  const problem = keyProblem(store, name, grants)
  const choose = (bucket: string, access: BucketAccess | "none") => {
    const next = { ...grants }
    if (access === "none") delete next[bucket]
    else next[bucket] = access
    setGrants(next)
  }
  const review = (yaml?: boolean) => {
    setTried(true)
    if (problem) return
    step.plan({
      title: t("s3.planKey", `${store.name}-${name}`, store.name),
      changes: createKey(store.name, name, grants),
      yaml,
    })
  }
  const options = (["none", "read", "readWrite"] as const).map((value) => ({
    value,
    label: t(`s3.keyAccess.${value}`),
  }))
  return (
    <PlanDrawer
      step={step}
      onClose={onClose}
      title={t("s3.newKey")}
      footer={<ReviewFooter onCancel={onClose} onReview={review} yaml label={t("action.create")} />}
    >
      <ReviewForm onReview={review}>
        <NameField
          label={t("s3.field.keyName")}
          hint={t("s3.keyNameHint", store.name)}
          error={tried && problem && problem !== "noBuckets" ? t(`s3.key.${problem}`) : undefined}
          value={name}
          onChange={setName}
        />
        <FormField
          label={t("s3.keyBuckets")}
          hint={t("s3.keyAccessHint")}
          errors={tried && problem === "noBuckets" ? [t("s3.key.noBuckets")] : []}
        >
          {store.buckets.length === 0 ? (
            <p className="type-meta text-muted-foreground">{t("s3.keyNoBucketsYet")}</p>
          ) : (
            <CardRows>
              {store.buckets.map((bucket) => (
                <CardRow key={bucket.name} label={bucket.s3Name}>
                  <Select
                    size="sm"
                    aria-label={t("s3.keyAccessOf", bucket.s3Name)}
                    value={grants[bucket.s3Name] ?? "none"}
                    onValueChange={(access) => choose(bucket.s3Name, access)}
                    items={options}
                  />
                </CardRow>
              ))}
            </CardRows>
          )}
        </FormField>
      </ReviewForm>
    </PlanDrawer>
  )
}

/** What the page says of a key's access when it cannot list it: an access Zeabur does not work out
 * is set in the key's YAML. */
function accessNote(access: AccessKey["access"]) {
  if (access?.type === "applying") return "s3.keyApplying"
  return access ? "s3.keyCustom" : undefined
}

/** A key's access, and a line for what is not set in Zeabur. */
function KeyAccess({ project, accessKey }: { project: string; accessKey: AccessKey }) {
  const { access } = accessKey
  const grants = access?.type === "policy" ? keyGrants(access.statements) : undefined
  return (
    <>
      {grants ? <Grants grants={grants} /> : null}
      <KeyNote
        project={project}
        accessKey={accessKey}
        note={grants ? undefined : accessNote(access)}
      />
    </>
  )
}

/** What to know of its access, why it cannot be revoked here, and the way to its YAML when that is
 * where either is set. */
function KeyNote({
  project,
  accessKey: { name, revocation },
  note,
}: {
  project: string
  accessKey: AccessKey
  note?: ReturnType<typeof accessNote>
}) {
  const t = useT()
  const said = [note && t(note), keptWords(t, revocation)].filter(Boolean)
  const inYaml = note === "s3.keyCustom" || revocation.type === "retained"
  if (said.length === 0 && !inYaml) return null
  return (
    <div className="flex flex-col items-start text-xs text-secondary">
      {said.map((line) => (
        <span key={line}>{line}</span>
      ))}
      {inYaml ? (
        <Link
          to="/projects/$project/objects"
          params={{ project }}
          search={{ object: objectKey(keyAddress(name)) }}
          className="underline underline-offset-2 hover:text-main"
        >
          {t("s3.keyYaml")}
        </Link>
      ) : null}
    </div>
  )
}

/** The buckets a key reaches and its access on each. */
function Grants({ grants }: { grants: Record<string, BucketAccess> }) {
  const t = useT()
  return (
    <span className="flex flex-wrap gap-1">
      {Object.entries(grants).map(([bucket, granted]) => (
        <Badge key={bucket} variant="outline">
          <span translate="no">{bucket}</span>
          <span className="text-muted-foreground">{t(`s3.keyAccess.${granted}`)}</span>
        </Badge>
      ))}
    </span>
  )
}
