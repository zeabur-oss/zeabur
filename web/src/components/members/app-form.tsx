// The form of a connected app, new or not, and what a review says about it.
import type { ReactNode } from "react"
import PlusIcon from "~icons/ph/plus"
import XIcon from "~icons/ph/x"

import { FormField, TrimmedInput } from "@/components/form-field"
import { SwitchField } from "@/components/input-field"
import { useT } from "@/i18n"
import {
  addressChanges,
  addressRow,
  MAX_ADDRESSES,
  validAppName,
  type AppForm,
  type ConnectedApp,
} from "@/model/connected-apps"
import { Button } from "@zeabur-oss/design-system/components/button"
import { RadioGroup, RadioOption } from "@zeabur-oss/design-system/components/radio"

/** The server's refusal of the value in one field: where it is, and what to write there. */
export interface FieldRefusal {
  at: (field: string) => boolean
  message: string
}

interface FieldsProps {
  form: AppForm
  onForm: (form: AppForm) => void
  /** Problems show once the person has asked for the review. */
  tried: boolean
  refusal: FieldRefusal | undefined
}

export function AppFields({
  app,
  ...props
}: FieldsProps & {
  /** The app under edit; nothing for a new one. */
  app?: ConnectedApp
}) {
  const t = useT()
  const { form, onForm, tried, refusal } = props
  // An app that signs in with a code has no address, and gets none here.
  const returns = !app || app.addresses.length > 0
  const others = app !== undefined && app.otherAudiences.length > 0
  return (
    <div className="flex flex-col gap-8">
      <FormField
        label={t("apps.name")}
        hint={t("apps.nameHint")}
        errors={tried && !validAppName(form.name) ? [t("apps.nameNeeded")] : []}
      >
        <TrimmedInput
          size="sm"
          value={form.name}
          autoComplete="off"
          placeholder="Grafana"
          onValue={(name) => onForm({ ...form, name })}
        />
      </FormField>
      {app ? null : <Where form={form} onForm={onForm} />}
      {returns ? <Addresses {...props} /> : null}
      <SwitchField
        label={t("apps.clusterAccess")}
        description={t(others ? "apps.otherAudiencesHint" : "apps.clusterAccessHint")}
        checked={form.clusterAccess}
        disabled={others}
        onChange={(clusterAccess) => onForm({ ...form, clusterAccess })}
      />
      <FormField
        label={t("apps.homeUrlOptional")}
        hint={t("apps.homeUrlHint")}
        errors={refusal?.at("homeUrl") ? [refusal.message] : []}
      >
        <AddressInput
          value={form.homeUrl}
          placeholder="https://grafana.example.com"
          refused={refusal?.at("homeUrl")}
          onValue={(homeUrl) => onForm({ ...form, homeUrl })}
        />
      </FormField>
    </div>
  )
}

function Where({ form, onForm }: Pick<FieldsProps, "form" | "onForm">) {
  const t = useT()
  return (
    <fieldset className="flex min-w-0 flex-col gap-3 text-sm">
      <legend className="mb-1 font-medium">{t("apps.where")}</legend>
      <p className="type-meta text-secondary">{t("apps.whereHint")}</p>
      <RadioGroup
        aria-label={t("apps.where")}
        value={form.kind}
        onValueChange={(kind) => onForm({ ...form, kind: kind === "device" ? "device" : "server" })}
      >
        <RadioOption
          value="server"
          label={t("apps.kind.server")}
          description={t("apps.kind.serverHint")}
        />
        <RadioOption
          value="device"
          label={t("apps.kind.device")}
          description={t("apps.kind.deviceHint")}
        />
      </RadioGroup>
    </fieldset>
  )
}

function Addresses({ form, onForm, tried, refusal }: FieldsProps) {
  const t = useT()
  const { addresses } = form
  const set = (next: AppForm["addresses"]) => onForm({ ...form, addresses: next })
  const problem = (index: number) => {
    if (refusal?.at(`addresses[${index}]`)) return [refusal.message]
    return tried && index === 0 && addresses.every(({ value }) => !value)
      ? [t("apps.addressNeeded")]
      : []
  }
  return (
    <fieldset className="flex min-w-0 flex-col gap-3 text-sm">
      <legend className="mb-1 font-medium">{t("apps.addresses")}</legend>
      <p className="type-meta text-secondary">{t("apps.addressesHint")}</p>
      {addresses.map(({ id, value }, index) => (
        <FormField key={id} hideLabel label={t("apps.address", index + 1)} errors={problem(index)}>
          <span className="flex items-center gap-2">
            <AddressInput
              value={value}
              placeholder="https://grafana.example.com/login/generic_oauth"
              refused={refusal?.at(`addresses[${index}]`)}
              onValue={(next) =>
                set(addresses.map((row) => (row.id === id ? { id, value: next } : row)))
              }
            />
            {addresses.length > 1 ? (
              <Button
                type="button"
                size="icon-xs"
                variant="muted"
                aria-label={t("apps.removeAddress", value || t("apps.address", index + 1))}
                title={t("apps.removeAddress", value || t("apps.address", index + 1))}
                onClick={() => set(addresses.filter((row) => row.id !== id))}
              >
                <XIcon aria-hidden="true" />
              </Button>
            ) : null}
          </span>
        </FormField>
      ))}
      {addresses.length < MAX_ADDRESSES ? (
        <div>
          <Button
            type="button"
            size="sm"
            variant="ghost"
            onClick={() => set([...addresses, addressRow()])}
          >
            <PlusIcon aria-hidden="true" data-icon="inline-start" />
            {t("apps.addAddress")}
          </Button>
        </div>
      ) : null}
    </fieldset>
  )
}

const focus = (input: HTMLInputElement | null) => input?.focus()

function AddressInput({
  value,
  placeholder,
  refused,
  onValue,
}: {
  value: string
  placeholder: string
  /** The server refused it, so the person goes on there. */
  refused?: boolean
  onValue: (value: string) => void
}) {
  return (
    <TrimmedInput
      ref={refused ? focus : undefined}
      size="sm"
      mono
      inputMode="url"
      value={value}
      autoComplete="off"
      spellCheck={false}
      className="w-full min-w-0"
      placeholder={placeholder}
      onValue={onValue}
    />
  )
}

/** A label over its value, in the drawer of an app. */
export function Value({ label, children }: { label: string; children: ReactNode }) {
  return (
    <div className="flex min-w-0 flex-col gap-1.5">
      <dt className="font-medium">{label}</dt>
      <dd className="min-w-0 text-secondary">{children}</dd>
    </div>
  )
}

/** Addresses in full, one on each line. */
export function AddressList({ addresses }: { addresses: string[] }) {
  return (
    <ul className="flex flex-col gap-1 font-mono text-xs leading-5 break-all" translate="no">
      {addresses.map((address) => (
        <li key={address}>{address}</li>
      ))}
    </ul>
  )
}

/** What connecting an app sets, before it is connected. */
export function NewAppValues({ form }: { form: AppForm }) {
  const t = useT()
  return (
    <dl className="flex flex-col gap-4">
      <Value label={t("apps.name")}>{form.name}</Value>
      <Value label={t("apps.where")}>{t(`apps.kind.${form.kind}`)}</Value>
      <Value label={t("apps.addresses")}>
        <AddressList addresses={form.addresses.map(({ value }) => value)} />
      </Value>
      {form.homeUrl ? (
        <Value label={t("apps.homeUrl")}>
          <AddressList addresses={[form.homeUrl]} />
        </Value>
      ) : null}
    </dl>
  )
}

/** What an edit changes, a sentence each. */
export function useEditLines(): (app: ConnectedApp, form: AppForm) => string[] {
  const t = useT()
  return (app, form) => {
    const { added, removed } = addressChanges(
      app.addresses,
      form.addresses.map(({ value }) => value),
    )
    const homeUrl = app.homeUrl ?? ""
    return [
      form.name === app.name ? "" : t("apps.plan.name", app.name, form.name),
      ...added.map((address) => t("apps.plan.addAddress", address)),
      ...removed.map((address) => t("apps.plan.removeAddress", address)),
      form.homeUrl === homeUrl
        ? ""
        : form.homeUrl
          ? t("apps.plan.homeUrl", form.homeUrl)
          : t("apps.plan.noHomeUrl"),
      app.clusterAccess && !form.clusterAccess ? t("apps.plan.noClusterAccess", app.name) : "",
    ].filter(Boolean)
  }
}
