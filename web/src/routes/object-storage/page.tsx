// One object store the SeaweedFS Operator runs, with a service's tabs: how it is, where to
// connect and its buckets, its pods' logs, events, and the operator's object as YAML.
import { useQuery } from "@tanstack/react-query"
import { getRouteApi, Link } from "@tanstack/react-router"
import { useState, type ReactNode } from "react"
import FolderIcon from "~icons/ph/folder"
import FolderOpenIcon from "~icons/ph/folder-open"
import GearSixIcon from "~icons/ph/gear-six"
import HardDrivesIcon from "~icons/ph/hard-drives"
import InfoIcon from "~icons/ph/info"
import KeyIcon from "~icons/ph/key"
import ListBulletsIcon from "~icons/ph/list-bullets"
import PlusIcon from "~icons/ph/plus"
import TextAlignLeftIcon from "~icons/ph/text-align-left"
import TrashIcon from "~icons/ph/trash"
import WarningIcon from "~icons/ph/warning"

import { objectStorageQuery } from "@/api/queries"
import * as zeabur from "@/api/zeabur"
import { ConnectServices } from "@/components/connect"
import { CopyText } from "@/components/copy-text"
import { FormField, NameField } from "@/components/form-field"
import { GateTip, useGate } from "@/components/gate"
import { ObjectStorageState } from "@/components/object-storage"
import { PlanDrawer, ReviewFooter, ReviewForm } from "@/components/plan/plan-drawer"
import { useDraftPlanner, usePlanner, usePlanStep } from "@/components/plan/planner"
import { Column, MissingIn } from "@/components/page"
import { Problem } from "@/components/problem"
import { RefusedKinds, Unusable } from "@/components/refused"
import { StatusPill } from "@/components/status"
import { Mono, useReveal } from "@/components/reveal"
import { CardRow, CardRows, CardSection, RevealRow, Warnings } from "@/components/store-detail"
import { useT, type Translate } from "@/i18n"
import type { Icon } from "@/lib/icon"
import { objectKey } from "@/lib/objects"
import { useQuantityFormat } from "@/lib/quantity"
import {
  bucketProblem,
  connectable,
  createKey,
  deleteObjectStorage,
  keyAddress,
  keyGrants,
  keyProblem,
  revokedOutside,
  revokeKey,
  scopedKeys,
  storeEvents,
  type AccessKey,
  type Bucket,
  type BucketAccess,
  type ObjectStorage,
} from "@/model/object-storage"
import type { Event } from "@/model/service"
import { useProjectEvents } from "@/routes/project/data"
import { BucketFilesTab, type BucketAt } from "@/routes/object-storage/files"
import { ObjectStorageSettings, storeRenaming } from "@/routes/object-storage/settings"
import { objectStorageTabs, type ObjectStorageTab } from "@/routes/search"
import { Since } from "@/routes/service/status-card"
import { dbWord } from "@/model/databases"
import { useLogsReadable } from "@/api/logs-access"
import { StatusDot } from "@/components/status"
import {
  FactValue,
  OverviewCard,
  OverviewFact,
  OverviewFacts,
  OverviewState,
} from "@/components/overview-card"
import {
  StoreMenu,
  StoreShell,
  useStoreKind,
  useStorePage,
  type ShellTab,
} from "@/routes/store/shell"
import { Events, MemberLogs } from "@/routes/service/views"
import { Alert, AlertDescription } from "@zeabur-oss/design-system/components/alert"
import { Badge } from "@zeabur-oss/design-system/components/badge"
import { Button } from "@zeabur-oss/design-system/components/button"
import { Select } from "@zeabur-oss/design-system/components/select"
import { Tooltip } from "@zeabur-oss/design-system/components/tooltip"
import { isRefused } from "@/lib/status"

const route = getRouteApi("/projects/$project/object-storage/$name")

const tabIcons: Record<ObjectStorageTab, Icon> = {
  overview: InfoIcon,
  files: FolderIcon,
  logs: TextAlignLeftIcon,
  events: ListBulletsIcon,
  settings: GearSixIcon,
}

const tabLabel = {
  overview: "tab.overview",
  files: "tab.files",
  logs: "tab.logs",
  events: "tab.events",
  settings: "tab.settings",
} as const

const REGION = "us-east-1"

export function ObjectStoragePage() {
  const t = useT()
  const { project, name } = route.useParams()
  const query = useQuery(objectStorageQuery(project))
  if (query.error)
    return (
      <Column>
        <Problem error={query.error} what={t("s3.title")} />
      </Column>
    )
  if (!query.data) return null
  const store = query.data.items.find((s) => s.name === name)
  if (!store)
    return (
      <Column>
        {isRefused(query.data.error) ? (
          <RefusedKinds errors={query.data.errors} />
        ) : (
          <MissingIn project={project} title={t("s3.notFound")} />
        )}
      </Column>
    )
  return (
    <Body
      project={project}
      store={store}
      updatedAt={query.dataUpdatedAt}
      failed={query.isRefetchError}
    />
  )
}

function Body({
  project,
  store,
  updatedAt,
  failed,
}: {
  project: string
  store: ObjectStorage
  updatedAt: number
  failed: boolean
}) {
  const t = useT()
  const search = route.useSearch()
  const navigate = route.useNavigate()
  const openFiles = (at: BucketAt) => void navigate({ search: { tab: "files", ...at }, hash: "" })
  const page = useStorePage(project, search.tab, objectStorageTabs)
  const { tab, shown, gates, unreadable, deleter, setTab, setPod, setPrevious } = page
  const kind = useStoreKind(`${t("s3.engine")}${store.version ? ` ${store.version}` : ""}`, store)
  const events = storeEvents(useProjectEvents(project), store)
  const entry = (id: ObjectStorageTab, render: () => ReactNode): ShellTab<ObjectStorageTab> => ({
    id,
    icon: tabIcons[id],
    label: t(tabLabel[id]),
    when: shown.includes(id),
    render,
  })
  return (
    <StoreShell
      project={project}
      icon={<HardDrivesIcon aria-hidden="true" className="size-5" />}
      renaming={storeRenaming(store)}
      state={<ObjectStorageState store={store} size="md" />}
      kind={kind}
      updatedAt={updatedAt}
      failed={failed}
      tab={tab}
      tabs={[
        entry("overview", () => (
          <Overview
            project={project}
            store={store}
            events={events}
            onLogs={() => setTab("logs")}
            onEvents={() => setTab("events")}
            onFiles={(bucket) => openFiles({ bucket })}
          />
        )),
        entry("files", () => (
          <BucketFilesTab
            project={project}
            store={store}
            bucket={search.bucket}
            prefix={search.prefix}
            file={search.file}
            onOpen={openFiles}
            onOverview={() => setTab("overview")}
          />
        )),
        entry("logs", () => (
          <MemberLogs
            project={project}
            source={{ name: store.name, pods: store.pods, containers: [] }}
            pod={search.pod}
            onPodChange={setPod}
            previous={search.previous}
            onPreviousChange={setPrevious}
          />
        )),
        entry("events", () => (
          <Events events={events} pod={search.pod} unreadable={unreadable} onPod={setPod} />
        )),
        entry("settings", () => (
          <ObjectStorageSettings
            project={project}
            store={store}
            mode={search.mode}
            onMode={page.setMode}
          />
        )),
      ]}
      tabsLabel={t("s3.tabs")}
      onTab={setTab}
      actions={
        <StoreMenu
          project={project}
          updatedAt={updatedAt}
          copy={`seaweeds/${store.name}`}
          deleteGate={gates("changeObjectStorage")}
          deleteLabel={t("s3.delete")}
          onDelete={() =>
            deleter.plan({
              title: t("title.delete", "Seaweed", store.name),
              changes: deleteObjectStorage(store),
            })
          }
        />
      }
    >
      {deleter.dialog}
    </StoreShell>
  )
}

function Overview({
  project,
  store,
  events,
  onLogs,
  onEvents,
  onFiles,
}: {
  project: string
  store: ObjectStorage
  events: Event[]
  onLogs: () => void
  onEvents: () => void
  onFiles: (bucket: string) => void
}) {
  const t = useT()
  const { amount } = useQuantityFormat()
  const logs = useLogsReadable(project)
  const ready = store.status.word === "ready"
  return (
    <div className="@container flex flex-col gap-5">
      <OverviewCard>
        <OverviewState
          health={store.status.health}
          word={t(dbWord(store.status))}
          since={!ready && store.message ? store.message : <Since of={store} />}
          actions={
            logs ? (
              <Button variant="secondary" onClick={onLogs}>
                {t("deployments.seeLogs")}
              </Button>
            ) : null
          }
        />
        <OverviewFacts>
          <OverviewFact label={t("s3.fact.parts")}>
            <FactValue>
              <StatusDot health={store.status.health} />
              {t("db.membersReady", store.ready, store.members)}
            </FactValue>
          </OverviewFact>
          <OverviewFact label={t("db.fact.storage")}>
            <FactValue>{store.storage ? amount(store.storage, "bytes") : "—"}</FactValue>
          </OverviewFact>
        </OverviewFacts>
      </OverviewCard>
      <Alert variant="warn">
        <WarningIcon aria-hidden="true" />
        <AlertDescription>{t("s3.oneCopy")}</AlertDescription>
      </Alert>
      <Unusable errors={store.errors} />
      <Warnings events={events} onEvents={onEvents} />
      <Connection project={project} store={store} />
      <Buckets project={project} store={store} onFiles={onFiles} />
      <Keys project={project} store={store} />
    </div>
  )
}

function Connection({ project, store }: { project: string; store: ObjectStorage }) {
  const t = useT()
  return (
    <CardSection id="s3-connect" title={t("db.connect")}>
      <ConnectServices project={project} database={connectable(store)} />
      {store.connection ? (
        <Credentials project={project} c={store.connection} accessKey={store.accessKey?.id} />
      ) : null}
    </CardSection>
  )
}

function Credentials({
  project,
  c,
  accessKey,
}: {
  project: string
  c: NonNullable<ObjectStorage["connection"]>
  accessKey?: string | null
}) {
  const t = useT()
  const revealed = useReveal(project, c.secretName)
  const values = revealed.secret?.values
  const endpoint = `http://${c.host}:${c.port}`
  const id = accessKey ?? (c.usernameKey ? values?.[c.usernameKey]?.value : undefined)
  return (
    <>
      <p className="type-meta text-muted-foreground">{t("db.inCluster")}</p>
      <CardRows>
        <CardRow label={t("s3.endpoint")}>
          <Mono text={endpoint} />
          <CopyText value={() => endpoint} label={t("common.copy")} />
        </CardRow>
        <CardRow label={t("s3.region")}>
          <Mono text={REGION} />
        </CardRow>
        <CardRow label={t("s3.accessKey")}>
          {id ? (
            <>
              <Mono text={id} />
              <CopyText value={() => id} label={t("common.copy")} />
            </>
          ) : null}
        </CardRow>
        <RevealRow
          label={t("s3.secretKey")}
          value={values?.[c.passwordKey]?.value}
          reveal={revealed}
        />
      </CardRows>
      {revealed.secret?.problem ? (
        <Problem problem={revealed.secret.problem} what={c.secretName} />
      ) : null}
    </>
  )
}

function Buckets({
  project,
  store,
  onFiles,
}: {
  project: string
  store: ObjectStorage
  onFiles: (bucket: string) => void
}) {
  const t = useT()
  const gate = useGate(project, "changeObjectStorage")
  const planner = useDraftPlanner(project)
  const { memory } = useQuantityFormat()
  const [adding, setAdding] = useState(false)
  const remove = (bucket: Bucket) =>
    planner.ask(zeabur.planDeleteBucket(project, store.name, bucket.s3Name), {
      title: t("s3.deleteBucket", bucket.s3Name),
      notes:
        bucket.deletesContents == null
          ? []
          : [t(bucket.deletesContents ? "s3.deletesFiles" : "s3.keepsFiles", bucket.s3Name)],
    })
  return (
    <CardSection
      id="s3-buckets"
      title={t("s3.buckets")}
      action={
        <GateTip gate={gate}>
          <Button variant="outline" size="xs" onClick={() => setAdding(true)}>
            <PlusIcon aria-hidden="true" data-icon="inline-start" />
            {t("s3.newBucket")}
          </Button>
        </GateTip>
      }
    >
      {store.buckets.length === 0 ? (
        <p className="type-meta text-muted-foreground">{t("s3.noBuckets")}</p>
      ) : (
        <ul className="flex flex-col divide-y divide-main rounded-lg border border-main bg-card">
          {store.buckets.map((bucket) => (
            <li key={bucket.name} className="flex min-w-0 items-center gap-3 py-2 pr-2 pl-4">
              <div className="flex min-w-0 flex-1 flex-col">
                <span className="truncate type-mono" translate="no">
                  {bucket.s3Name}
                </span>
                <span className="truncate type-meta text-muted-foreground">
                  {bucket.usedBytes != null
                    ? t("s3.usage", memory(bucket.usedBytes), bucket.objects ?? 0)
                    : t("s3.noUsage")}
                </span>
                {bucket.message ? (
                  <span className="type-meta wrap-anywhere text-muted-foreground">
                    {bucket.message}
                  </span>
                ) : null}
              </div>
              {bucket.phase && bucket.health !== "ok" ? (
                <StatusPill health={bucket.health} size="sm">
                  {bucket.phase}
                </StatusPill>
              ) : null}
              <Tooltip content={t("bucketFiles.browse", bucket.s3Name)}>
                <Button
                  variant="ghost"
                  size="icon-xs"
                  aria-label={t("bucketFiles.browse", bucket.s3Name)}
                  onClick={() => onFiles(bucket.s3Name)}
                >
                  <FolderOpenIcon aria-hidden="true" />
                </Button>
              </Tooltip>
              <GateTip gate={gate}>
                <Button
                  variant="ghost"
                  size="icon-xs"
                  aria-label={t("s3.deleteBucket", bucket.s3Name)}
                  onClick={() => remove(bucket)}
                >
                  <TrashIcon aria-hidden="true" />
                </Button>
              </GateTip>
            </li>
          ))}
        </ul>
      )}
      {adding ? (
        <NewBucketDrawer project={project} store={store} onClose={() => setAdding(false)} />
      ) : null}
      {planner.dialog}
    </CardSection>
  )
}

function NewBucketDrawer({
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
  const [tried, setTried] = useState(false)
  const [failure, setFailure] = useState<unknown>(undefined)
  const step = usePlanStep(project, onClose)
  const problem = bucketProblem(
    name,
    store.buckets.map((b) => b.s3Name),
  )
  const review = () => {
    setTried(true)
    if (problem) return
    setFailure(undefined)
    void zeabur
      .planNewBucket(project, store.name, { bucket: name })
      .then(({ changes }) => step.plan({ title: t("s3.planBucket", name, store.name), changes }))
      .catch(setFailure)
  }
  return (
    <PlanDrawer
      step={step}
      onClose={onClose}
      title={t("s3.newBucket")}
      footer={<ReviewFooter onCancel={onClose} onReview={review} />}
    >
      <ReviewForm onReview={review}>
        <NameField
          label={t("s3.field.bucket")}
          hint={t("s3.bucketRule")}
          error={tried && problem ? t(`s3.bucket.${problem}`) : undefined}
          value={name}
          onChange={setName}
        />
        {failure ? <Problem error={failure} /> : null}
      </ReviewForm>
    </PlanDrawer>
  )
}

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

function Keys({ project, store }: { project: string; store: ObjectStorage }) {
  const t = useT()
  const gate = useGate(project, "changeObjectStorage")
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
    <CardSection
      id="s3-keys"
      title={t("s3.keys")}
      action={
        <GateTip gate={gate}>
          <Button variant="outline" size="xs" onClick={() => setAdding(true)}>
            <PlusIcon aria-hidden="true" data-icon="inline-start" />
            {t("s3.newKey")}
          </Button>
        </GateTip>
      }
    >
      {keys.length === 0 ? (
        <p className="type-meta text-muted-foreground">{t("s3.keysEmpty")}</p>
      ) : (
        <ul className="flex flex-col divide-y divide-main rounded-lg border border-main bg-card">
          {keys.map((key) => (
            <KeyRow
              key={key.name}
              project={project}
              store={store}
              accessKey={key}
              onRevoke={revoke}
            />
          ))}
        </ul>
      )}
      {adding ? (
        <NewKeyDrawer project={project} store={store} onClose={() => setAdding(false)} />
      ) : null}
      {planner.dialog}
    </CardSection>
  )
}

type Revocable = Extract<AccessKey["revocation"], { type: "deletes" }>

function KeyRow({
  project,
  store,
  accessKey,
  onRevoke,
}: {
  project: string
  store: ObjectStorage
  accessKey: AccessKey
  onRevoke: (key: AccessKey, revocation: Revocable) => void
}) {
  const t = useT()
  const [open, setOpen] = useState(false)
  const { name, revocation } = accessKey
  const connection = keyConnection(store, accessKey)
  return (
    <li className="flex min-w-0 flex-col gap-2 py-2 pr-2 pl-4">
      <div className="flex min-w-0 items-center gap-3">
        <KeyIcon aria-hidden="true" className="size-4 shrink-0 text-muted-foreground" />
        <div className="flex min-w-0 flex-1 flex-col gap-1">
          <span className="truncate type-mono" translate="no">
            {name}
          </span>
          <KeyAccess project={project} accessKey={accessKey} />
        </div>
        <KeyPhase phase={accessKey.phase} />
        {connection ? (
          <Button variant="ghost" size="xs" aria-expanded={open} onClick={() => setOpen(!open)}>
            {t(open ? "s3.keyHide" : "s3.keyShow")}
          </Button>
        ) : null}
        {revocation.type === "deletes" ? (
          <RevokeKey
            project={project}
            name={name}
            onRevoke={() => onRevoke(accessKey, revocation)}
          />
        ) : null}
      </div>
      {open && connection ? (
        <Credentials project={project} c={connection} accessKey={accessKey.id} />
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

function RevokeKey({
  project,
  name,
  onRevoke,
}: {
  project: string
  name: string
  onRevoke: () => void
}) {
  const t = useT()
  const gate = useGate(project, "changeObjectStorage")
  return (
    <GateTip gate={gate}>
      <Button
        variant="ghost"
        size="icon-xs"
        aria-label={t("s3.revokeKey", name)}
        onClick={onRevoke}
      >
        <TrashIcon aria-hidden="true" />
      </Button>
    </GateTip>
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

/** A key's access, why it cannot be revoked here, and the way to its YAML when that is where
 * either is set. */
function KeyAccess({ project, accessKey }: { project: string; accessKey: AccessKey }) {
  const t = useT()
  const { access, name, revocation } = accessKey
  const grants = access?.type === "policy" ? keyGrants(access.statements) : undefined
  const note = grants ? undefined : accessNote(access)
  const notes = [note && t(note), keptWords(t, revocation)].filter((words) => words !== undefined)
  const inYaml = note === "s3.keyCustom" || revocation.type === "retained"
  return (
    <>
      {grants ? <Grants grants={grants} /> : null}
      {notes.map((words) => (
        <span key={words} className="type-meta text-muted-foreground">
          {words}
        </span>
      ))}
      {inYaml ? (
        <Link
          to="/projects/$project/objects"
          params={{ project }}
          search={{ object: objectKey(keyAddress(name)), view: "yaml" }}
          className="self-start type-meta text-muted-foreground underline underline-offset-2 hover:text-main"
        >
          {t("s3.keyYaml")}
        </Link>
      ) : null}
    </>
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
