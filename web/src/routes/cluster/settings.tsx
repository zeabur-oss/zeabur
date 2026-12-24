import { type UseMutationResult, useMutation, useQuery } from "@tanstack/react-query"
import { Link } from "@tanstack/react-router"
import { type ComponentProps, type ReactNode, useId, useState } from "react"
import { toast } from "sonner"
import ArrowSquareOutIcon from "~icons/ph/arrow-square-out"

import { type Schemas } from "@/api/client"
import * as zeabur from "@/api/zeabur"
import { accountQuery } from "@/api/members"
import { rules } from "@/api/rules"
import {
  clusterNameQuery,
  clusterQuery,
  metricsStoreQuery,
  refresh,
  refreshHistories,
  signInSettingQuery,
  setQueryData,
} from "@/api/queries"
import { Hint, Row, Rows, Segmented } from "@/components/bits"
import { usePages } from "@/components/gate"
import { Notifications } from "@/components/notifications"
import { Contents } from "@/components/part-nav"
import { Problem } from "@/components/problem"
import { UnreadKinds } from "@/components/refused"
import { StatusPill } from "@/components/status"
import { Button } from "@zeabur-oss/design-system/components/button"
import { Input } from "@zeabur-oss/design-system/components/input"
import { Label } from "@zeabur-oss/design-system/components/label"
import { Switch } from "@zeabur-oss/design-system/components/switch"
import { useT } from "@/i18n"
import { nameSourceOf } from "@/lib/cluster-name"
import { isRefused, providerState, type ProviderState } from "@/lib/status"
import { DomainsSection } from "@/routes/cluster/domains"
import { ClusterFrame } from "@/routes/cluster/frame"
import { GitHubSettings } from "@/routes/cluster/github-app"
import { IssuersSection } from "@/routes/cluster/issuers"
import { PublicAddressesSection } from "@/routes/cluster/public-addresses"
import { Section } from "@/routes/cluster/section"

const contents = [
  { id: "settings-cluster-name", title: "settings.clusterName" },
  { id: "settings-sign-in", title: "settings.signIn" },
  { id: "cluster-domains", title: "domains.title" },
  { id: "cluster-public-addresses", title: "publicAddresses.title" },
  { id: "cluster-certificates", title: "issuers.title" },
  { id: "github-app", title: "githubApp.title" },
  { id: "cluster-notifications", title: "notify.title" },
  { id: "settings-metrics-store", title: "settings.metricsStore" },
] as const

const ids = contents.map((c) => c.id)

/** What a person sets up once, one under the other, with the list of it at the left. */
export function ClusterSettingsPage() {
  const t = useT()
  const github = usePages(["githubApp"]).open
  const notifications = usePages(["notifications"]).open
  return (
    <ClusterFrame tab="settings">
      <Contents
        label={t("cluster.settings")}
        parts={ids}
        name={(id) => t(contents.find((c) => c.id === id)?.title ?? "cluster.settings")}
      >
        <ClusterNamePanel />
        <SignInPanel />
        <DomainsSection />
        <PublicAddressesSection />
        <IssuersSection />
        {github ? <GitHubSettings /> : null}
        {notifications ? <NotificationsSection /> : null}
        <MetricsStorePanel />
      </Contents>
    </ClusterFrame>
  )
}

/** Where node, runtime-security and system alerts go. */
function NotificationsSection() {
  const t = useT()
  return (
    <Section
      id="cluster-notifications"
      title={t("notify.title")}
      description={t("notify.clusterIntro")}
    >
      <Notifications />
    </Section>
  )
}

function Box({ children }: { children: ReactNode }) {
  return <div className="rounded-xl border border-v2-border bg-card px-5 py-4">{children}</div>
}

type NameSetting = Schemas.ClusterNameSetting

function ClusterNamePanel() {
  const t = useT()
  const setting = useQuery(clusterNameQuery)
  const cluster = useQuery(clusterQuery)
  return (
    <Section id="settings-cluster-name" title={t("settings.clusterName")}>
      <Box>
        {setting.data && cluster.data ? (
          <NameForm
            key={`${setting.data.name ?? ""}/${cluster.data.name}`}
            setting={setting.data}
            cluster={cluster.data}
          />
        ) : setting.isError || cluster.isError ? (
          <Problem error={setting.error ?? cluster.error} />
        ) : (
          <p className="text-sm text-muted-foreground">…</p>
        )}
      </Box>
    </Section>
  )
}

function NameForm({ setting, cluster }: { setting: NameSetting; cluster: Schemas.Cluster }) {
  const t = useT()
  const inputId = useId()
  const [draft, setDraft] = useState(cluster.name)
  const save = useMutation({
    mutationFn: async (name: string | null) => await zeabur.setClusterName({ name }),
    onSuccess: (next) => {
      setQueryData(clusterNameQuery, next)
      void refresh(clusterQuery, true)
      toast.success(t("settings.storeSaved"))
    },
  })
  const { keeps, editable } = rightsOf(setting)
  const changed = draft.trim() !== "" && draft.trim() !== cluster.name
  const source = <span className="text-xs text-muted-foreground">{nameSourceOf(cluster, t)}</span>
  const who = (
    <StoreWho
      id={`${inputId}-who`}
      storedIn={setting.storedIn}
      local={t("settings.clusterNameLocal")}
      denied={keeps && !editable}
    />
  )
  const label = (
    <>
      {editable ? (
        <label htmlFor={inputId}>{t("settings.clusterNameLabel")}</label>
      ) : (
        t("settings.clusterNameLabel")
      )}
      <Hint label={t("settings.clusterName")}>{t("settings.clusterNameHint")}</Hint>
    </>
  )
  return (
    <div className="flex flex-col gap-4">
      <UnreadKinds errors={setting.errors} />
      <Rows>
        <Row label={label}>
          <StoredValue
            inputId={inputId}
            editable={editable}
            draft={draft}
            setDraft={setDraft}
            save={save}
            canSave={changed}
            reset={setting.name ? t("settings.clusterNameReset") : undefined}
            what={t("settings.clusterName")}
            mark={source}
            who={who}
            input={{
              maxLength: rules["ClusterNameChange.name"].maxLength,
              translate: "no",
            }}
          >
            <span className="break-all" translate="no">
              {cluster.name}
            </span>
          </StoredValue>
        </Row>
      </Rows>
    </div>
  )
}

type StoreSetting = Schemas.MetricsStoreSetting

const storeHealth = {
  installed: "ok",
  "not-installed": "warn",
  failed: "fail",
} as const satisfies Record<Exclude<ProviderState, "refused">, "ok" | "warn" | "fail">

function MetricsStorePanel() {
  const t = useT()
  const store = useQuery(metricsStoreQuery)
  return (
    <Section
      id="settings-metrics-store"
      title={t("settings.metricsStore")}
      action={<Hint label={t("settings.metricsStore")}>{t("settings.storeTenancy")}</Hint>}
    >
      <Box>
        {store.data ? (
          <StoreForm key={store.data.service} setting={store.data} />
        ) : store.isError ? (
          <Problem error={store.error} />
        ) : (
          <p className="text-sm text-muted-foreground">…</p>
        )}
      </Box>
    </Section>
  )
}

function StoreForm({ setting }: { setting: StoreSetting }) {
  const t = useT()
  const inputId = useId()
  const [draft, setDraft] = useState(setting.service)
  const save = useMutation({
    mutationFn: async (service: string | null) => await zeabur.setMetricsStore({ service }),
    onSuccess: (next) => {
      setQueryData(metricsStoreQuery, next)
      // Every history was read from the store this replaces.
      void refreshHistories()
      toast.success(t("settings.storeSaved"))
    },
  })
  const { keeps, editable } = rightsOf(setting)
  // Another failure of the store shows as its status.
  const { error } = setting
  const unread = error && isRefused(error) ? [...setting.errors, error] : setting.errors
  const changed = draft.trim() !== setting.service
  const isDefault = setting.service === setting.default
  const defaultMark = isDefault ? (
    <span className="text-xs text-muted-foreground">{t("settings.storeIsDefault")}</span>
  ) : null
  const who = (
    <StoreWho
      id={`${inputId}-who`}
      storedIn={setting.storedIn}
      local={t("settings.storeLocal")}
      denied={keeps && !editable}
    />
  )
  return (
    <div className="flex flex-col gap-4">
      <UnreadKinds errors={unread} />
      <Rows>
        <Row
          label={
            <>
              {editable ? (
                <label htmlFor={inputId}>{t("settings.store")}</label>
              ) : (
                t("settings.store")
              )}
              <Hint label={t("settings.store")}>{t("settings.storeHint")}</Hint>
            </>
          }
        >
          <StoredValue
            inputId={inputId}
            editable={editable}
            draft={draft}
            setDraft={setDraft}
            save={save}
            canSave={changed}
            reset={setting.source === "setting" ? t("settings.storeReset") : undefined}
            what={t("settings.metricsStore")}
            mark={defaultMark}
            who={who}
            input={{ mono: true }}
          >
            <span className="type-mono break-all" translate="no">
              {setting.service}
            </span>
          </StoredValue>
        </Row>
        <StoreState setting={setting} />
      </Rows>
    </div>
  )
}

/** Whether the store answers, and the default it replaces. */
function StoreState({ setting }: { setting: StoreSetting }) {
  const t = useT()
  const { error } = setting
  const state = providerState(error)
  return (
    <>
      {state === "refused" ? null : (
        <Row label={t("settings.storeState")}>
          <span className="flex flex-wrap items-center gap-2" data-store-state={state}>
            <StatusPill health={storeHealth[state]} size="sm">
              {t(`settings.storeState.${state}`)}
            </StatusPill>
            {setting.source === "setting" ? (
              <span className="text-xs text-muted-foreground">{t("settings.storeChosen")}</span>
            ) : null}
            {error ? (
              <span className="font-mono text-xs break-all text-muted-foreground" translate="no">
                {error.message}
              </span>
            ) : null}
          </span>
        </Row>
      )}
      {setting.service === setting.default ? null : (
        <Row label={t("settings.storeDefault")}>
          <span className="type-mono break-all" translate="no">
            {setting.default}
          </span>
        </Row>
      )}
    </>
  )
}

/** A value kept in a setting: a form for those who may change it, else the value as it is. */
function StoredValue({
  inputId,
  editable,
  draft,
  setDraft,
  save,
  canSave,
  reset,
  what,
  mark,
  who,
  input,
  children,
}: {
  inputId: string
  editable: boolean
  draft: string
  setDraft: (draft: string) => void
  save: UseMutationResult<unknown, Error, string | null>
  canSave: boolean
  /** The reset button's label, when there is a stored value to reset. */
  reset?: string
  what: string
  mark: ReactNode
  who: ReactNode
  input: Partial<ComponentProps<typeof Input>>
  children: ReactNode
}) {
  const t = useT()
  if (!editable) {
    return (
      <div className="flex flex-col gap-2">
        <span className="flex flex-wrap items-baseline gap-x-2">
          {children}
          {mark}
        </span>
        {who}
      </div>
    )
  }
  return (
    <form
      className="flex flex-col gap-2"
      onSubmit={(event) => {
        event.preventDefault()
        save.mutate(draft.trim())
      }}
    >
      <div className="flex flex-wrap items-center gap-2">
        <Input
          {...input}
          id={inputId}
          value={draft}
          onChange={(event) => setDraft(event.target.value)}
          disabled={save.isPending}
          autoComplete="off"
          className="min-w-64 flex-1"
          aria-describedby={`${inputId}-who`}
        />
        {mark}
        <Button type="submit" size="sm" disabled={!canSave || save.isPending}>
          {t("settings.storeSave")}
        </Button>
        {reset ? (
          <Button
            type="button"
            size="sm"
            variant="outline"
            disabled={save.isPending}
            onClick={() => save.mutate(null)}
          >
            {reset}
          </Button>
        ) : null}
      </div>
      {who}
      {save.isError ? <Problem error={save.error} what={what} /> : null}
    </form>
  )
}

type SignInSetting = Schemas.SignInSetting

function SignInPanel() {
  const t = useT()
  const setting = useQuery(signInSettingQuery)
  return (
    <Section
      id="settings-sign-in"
      title={t("settings.signIn")}
      description={t("settings.signInLead")}
    >
      <Box>
        {setting.data ? (
          <SignInForm setting={setting.data} />
        ) : setting.isError ? (
          <Problem error={setting.error} />
        ) : (
          <p className="text-sm text-muted-foreground">…</p>
        )}
      </Box>
    </Section>
  )
}

function SignInForm({ setting }: { setting: SignInSetting }) {
  const t = useT()
  const save = useMutation({
    mutationFn: async (body: Schemas.SignInChange) => await zeabur.setSignInSetting(body),
    onSuccess: (next) => {
      setQueryData(signInSettingQuery, next)
      toast.success(t("settings.storeSaved"))
    },
  })
  const editable = !setting.canChange.denied && setting.errors.length === 0
  return (
    <div className="flex flex-col gap-4">
      <UnreadKinds errors={setting.errors} />
      <Rows>
        <TeamsRow setting={setting} editable={editable} save={save} />
        <AdminAal3Row setting={setting} editable={editable} save={save} />
      </Rows>
      <StoreWho storedIn={setting.storedIn} denied={!editable} />
      {save.isError ? <Problem error={save.error} what={t("settings.signIn")} /> : null}
    </div>
  )
}

type SignInSave = UseMutationResult<SignInSetting, Error, Schemas.SignInChange>
type SignInRowProps = { setting: SignInSetting; editable: boolean; save: SignInSave }

function TeamsRow({ setting, editable, save }: SignInRowProps) {
  const t = useT()
  return (
    <Row
      label={
        <>
          {t("settings.teams")}
          <Hint label={t("settings.teams")}>{t("settings.teamsHint")}</Hint>
        </>
      }
    >
      <div className="flex flex-col items-start gap-1.5">
        {editable ? (
          <Segmented
            label={t("settings.teams")}
            value={setting.teams}
            onChange={(teams) => {
              if (!save.isPending && teams !== setting.teams) save.mutate({ teams })
            }}
            options={(["single", "multiple"] as const).map((value) => ({
              value,
              label: t(`settings.teams.${value}`),
            }))}
          />
        ) : (
          <span>{t(`settings.teams.${setting.teams}`)}</span>
        )}
        <p className="text-xs text-muted-foreground">
          {setting.adminAal3 && setting.teams === "single"
            ? t("settings.teams.aal3")
            : t(`settings.teams.${setting.teams}Means`)}
        </p>
      </div>
    </Row>
  )
}

function AdminAal3Row({ setting, editable, save }: SignInRowProps) {
  const t = useT()
  const switchId = useId()
  // Turning it off never locks anyone out; turning it on needs a passkey of your own that counts.
  const mayTurnOn = setting.adminAal3 || setting.deviceBoundPasskey
  return (
    <Row label={t("settings.adminAccounts")}>
      <div className="flex flex-col gap-1.5">
        <div className="flex items-center gap-2">
          <Switch
            id={switchId}
            size="sm"
            checked={setting.adminAal3}
            disabled={!editable || !mayTurnOn || save.isPending}
            onCheckedChange={(adminAal3) => save.mutate({ adminAal3 })}
          />
          <Label htmlFor={switchId}>{t("settings.adminAal3")}</Label>
          <Hint label={t("settings.adminAal3Trust")}>{t("settings.adminAal3TrustHint")}</Hint>
        </div>
        <p className="text-xs text-muted-foreground">{t("settings.adminAal3Means")}</p>
        {editable && !mayTurnOn ? <AddDeviceBoundPasskey /> : null}
      </div>
    </Row>
  )
}

function StoreWho({
  id,
  storedIn,
  local,
  denied,
}: {
  id?: string
  storedIn?: { namespace?: string | null } | null
  local?: string
  denied: boolean
}) {
  const t = useT()
  return (
    <p id={id} className="text-xs text-muted-foreground">
      {storedIn ? t("settings.storeWho") : local}
      {denied ? ` ${t("settings.storeDenied")}` : ""}
      {storedIn ? (
        <Hint label={t("settings.storeWhereLabel")}>
          {t("settings.storeWhere", storedIn.namespace ?? "")}
        </Hint>
      ) : null}
    </p>
  )
}

function AddDeviceBoundPasskey() {
  const t = useT()
  const url = useQuery(accountQuery).data?.manageSignInUrl
  return (
    <p className="text-xs">
      {t("settings.adminAal3NeedsPasskey")}{" "}
      {url ? (
        <a
          href={url}
          target="_blank"
          rel="noreferrer"
          className="inline-flex items-center gap-1 text-foreground hover:underline"
        >
          {t("settings.adminAal3AddPasskey")}
          <ArrowSquareOutIcon aria-hidden="true" className="size-3" />
          <span className="sr-only">{t("common.newTab")}</span>
        </a>
      ) : (
        <Link to="/settings" className="text-foreground hover:underline">
          {t("settings.adminAal3AddPasskey")}
        </Link>
      )}
    </p>
  )
}

/** Whether Zeabur keeps the setting, and whether the person may change it there. */
function rightsOf(setting: {
  storedIn?: Schemas.ObjectReference | null
  canChange: Schemas.AccessReview
}) {
  const keeps = Boolean(setting.storedIn)
  return { keeps, editable: keeps && !setting.canChange.denied }
}
