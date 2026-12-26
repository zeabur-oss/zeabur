// The keys of an object store for tools outside Zeabur: what each reaches, its values, making one
// and revoking one.
import { Facts, Fact } from "@zeabur-oss/design-system/components/facts"
import { Collapsible, CollapsibleTrigger } from "@zeabur-oss/design-system/components/collapsible"
import { Card } from "@zeabur-oss/design-system/components/card"
import { ListRow } from "@zeabur-oss/design-system/components/list-row"
import { Section } from "@zeabur-oss/design-system/components/section"
import { Link } from "@tanstack/react-router"
import { useState } from "react"
import DotsThreeIcon from "~icons/ph/dots-three"
import PlusIcon from "~icons/ph/plus"

import { EmptyLine } from "@/components/empty-page"
import { FormField, NameField } from "@/components/form-field"
import { useGate } from "@/components/gate"
import { PlanDrawer, ReviewFooter, ReviewForm } from "@/components/plan/plan-drawer"
import { usePlanner, usePlanStep } from "@/components/plan/planner"
import { StatusPill } from "@/components/status"

import { useT, type Translate } from "@/i18n"
import { objectKey } from "@/lib/objects"
import {
  createKey,
  keyAddress,
  keyGrants,
  keyProblem,
  revokedOutside,
  revokeKey,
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

type Revocable = Extract<AccessKey["revocation"], { type: "deletes" }>

export function Keys({ project, store }: { project: string; store: ObjectStorage }) {
  const t = useT()
  const { open } = useGate(project, "changeObjectStorage")
  const planner = usePlanner(project)
  const [adding, setAdding] = useState(false)
  const keys = scopedKeys(store)
  const revoke = (key: AccessKey, revocation: Revocable) => {
    const { name } = key
    const others = revokedOutside(key)
    planner.plan({
      title: t("s3.revokeKey", name),
      changes: revokeKey(revocation),
      summary: {
        lines: [t("s3.revokeNote", name)],
        action: t("s3.revoke"),
        rows: others.length > 0 ? [{ title: t("s3.revokeOthers", t("common.list", others)) }] : [],
      },
    })
  }
  return (
    <Section
      id="s3-keys"
      title={t("s3.keys")}
      action={
        open ? (
          <Button variant="secondary" onClick={() => setAdding(true)}>
            <PlusIcon aria-hidden="true" />
            {t("s3.newKey")}
          </Button>
        ) : null
      }
    >
      <Card>
        {keys.length === 0 ? (
          <EmptyLine>{t("s3.keysEmpty")}</EmptyLine>
        ) : (
          <ul>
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
      </Card>
      {adding ? (
        <NewKeyDrawer project={project} store={store} onClose={() => setAdding(false)} />
      ) : null}
      {planner.dialog}
    </Section>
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
  onRevoke?: (key: AccessKey, revocation: Revocable) => void
}) {
  const t = useT()
  const [open, setOpen] = useState(false)
  const { name, revocation } = accessKey
  const connection = keyConnection(store, accessKey)
  return (
    <Collapsible open={open} onOpenChange={setOpen} render={<li />}>
      <ListRow
        as="div"
        title={
          <span className="type-mono" translate="no">
            {name}
          </span>
        }
        description={<KeyAccess project={project} accessKey={accessKey} />}
        meta={<KeyPhase phase={accessKey.phase} />}
        actions={
          <>
            {connection ? (
              <CollapsibleTrigger>{t(open ? "s3.keyHide" : "s3.keyShow")}</CollapsibleTrigger>
            ) : null}
            {revocation.type === "deletes" && onRevoke ? (
              <Menu>
                <MenuTrigger
                  render={
                    <Button variant="ghost" icon aria-label={t("connect.actionsFor", name)} />
                  }
                >
                  <DotsThreeIcon aria-hidden="true" />
                </MenuTrigger>
                <MenuContent align="end">
                  <MenuItem onClick={() => onRevoke(accessKey, revocation)}>
                    {t("s3.revoke")}
                  </MenuItem>
                </MenuContent>
              </Menu>
            ) : null}
          </>
        }
      />
      {open && connection ? (
        <div className="border-t border-rule">
          <Credentials project={project} connection={connection} accessKey={accessKey.id} />
        </div>
      ) : null}
    </Collapsible>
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
  return <StatusPill health={phase === "Failed" ? "fail" : "progress"}>{phase}</StatusPill>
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
  const review = () => {
    setTried(true)
    if (problem) return
    step.plan({
      title: t("s3.planKey", `${store.name}-${name}`, store.name),
      changes: createKey(store.name, name, grants),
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
      footer={<ReviewFooter onCancel={onClose} onReview={review} />}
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
            <p className="type-meta text-secondary">{t("s3.keyNoBucketsYet")}</p>
          ) : (
            <Facts>
              {store.buckets.map((bucket) => (
                <Fact key={bucket.name} label={bucket.s3Name}>
                  <Select
                    aria-label={t("s3.keyAccessOf", bucket.s3Name)}
                    value={grants[bucket.s3Name] ?? "none"}
                    onValueChange={(access) => choose(bucket.s3Name, access)}
                    items={options}
                  />
                </Fact>
              ))}
            </Facts>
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
        <Badge key={bucket}>
          <span translate="no">{bucket}</span>
          <span className="text-secondary">{t(`s3.keyAccess.${granted}`)}</span>
        </Badge>
      ))}
    </span>
  )
}
