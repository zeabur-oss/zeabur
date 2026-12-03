import type { Schemas } from "@/api/client"
import { rules } from "@/api/rules"
import { AlertmanagerChannelKind } from "@/api/zeabur"
import { fits } from "@/model/rules"

type Settings = Schemas.AlertmanagerChannelSettings
export type ChannelKind = Settings["kind"]
export type Event = Schemas.AlertmanagerEvent

const NAME = rules["NotificationsPlanRequest.add.name"]
export const NAME_MAX = NAME.maxLength

export const KINDS = Object.values(AlertmanagerChannelKind).filter(
  (kind): kind is ChannelKind => kind !== "other",
)

type Of<K extends ChannelKind> = Extract<Settings, { kind: K }>
type FieldsOf<K extends ChannelKind> = Exclude<keyof Of<K>, "kind">
export type Field = { [K in ChannelKind]: FieldsOf<K> }[ChannelKind]

/** The fields of each kind, in order, each with whether the schema lets it stay empty. */
export const FIELDS: {
  [K in ChannelKind]: {
    [F in FieldsOf<K>]-?: [F, undefined extends Of<K>[F] ? true : false]
  }[FieldsOf<K>][]
} = {
  slack: [["webhookUrl", false]],
  discord: [["webhookUrl", false]],
  telegram: [
    ["botToken", false],
    ["chatId", false],
  ],
  email: [
    ["to", false],
    ["from", false],
    ["smarthost", false],
    ["username", true],
    ["password", true],
  ],
  webhook: [
    ["url", false],
    ["bearerToken", true],
  ],
  ntfy: [
    ["server", true],
    ["topic", false],
    ["accessToken", true],
  ],
}

/** Fields whose value goes into the Secret: typed as passwords and never shown again. */
export const SECRET_FIELDS: Field[] = [
  "webhookUrl",
  "botToken",
  "password",
  "url",
  "bearerToken",
  "accessToken",
]

/** Fields kept in the channel's Secret. An edit shows them empty, and empty keeps them. */
export const STORED_FIELDS: Field[] = [...SECRET_FIELDS, "server", "topic"]

export interface ChannelForm {
  name: string
  kind: ChannelKind
  values: Partial<Record<Field, string>>
  events: Event[]
}

export function nameProblem(name: string): boolean {
  return !fits(name, NAME)
}

/** The fields still needed, in order: required and empty, or a chat ID that is not a number. */
export function missing(form: ChannelForm): Field[] {
  return FIELDS[form.kind]
    .filter(([field, optional]) => {
      const value = form.values[field]?.trim() ?? ""
      if (field === "chatId") return !/^-?\d+$/.test(value) || Number(value) === 0
      return !optional && value === ""
    })
    .map(([field]) => field)
}

/** The fields still needed in an edit: a stored field may stay empty, but ntfy's topic is stored
 * with its server, so a new server needs the topic again. */
export function missingInEdit(form: ChannelForm): Field[] {
  const typed = (field: Field) => (form.values[field]?.trim() ?? "") !== ""
  const needed = missing(form).filter((field) => !STORED_FIELDS.includes(field))
  return typed("server") && !typed("topic") ? [...needed, "topic"] : needed
}

/** The form of a channel to edit: its shown settings, the stored ones empty. */
export function formOf(channel: Schemas.AlertmanagerChannel): ChannelForm {
  return {
    name: channel.name,
    kind: channel.kind as ChannelKind,
    values: { ...channel.fields },
    events: channel.events,
  }
}

export function settingsOf(form: ChannelForm): Settings {
  const v = (field: Field) => form.values[field]?.trim() ?? ""
  switch (form.kind) {
    case "slack":
    case "discord":
      return { kind: form.kind, webhookUrl: v("webhookUrl") }
    case "telegram":
      return { kind: "telegram", botToken: v("botToken"), chatId: Number(v("chatId")) }
    case "email":
      return {
        kind: "email",
        to: v("to"),
        from: v("from"),
        smarthost: v("smarthost"),
        username: v("username"),
        password: form.values.password ?? "",
      }
    case "webhook":
      return { kind: "webhook", url: v("url"), bearerToken: v("bearerToken") }
    case "ntfy":
      return { kind: "ntfy", server: v("server"), topic: v("topic"), accessToken: v("accessToken") }
  }
}

export const statusHealth = { active: "ok", rejected: "fail", waiting: "idle" } as const

/** The first line of the channels: the server's verdict, unless channels that could not be read
 * leave it unknown. A channel that was refused or is still loading stays the first thing to say. */
export function verdictOf(data: Pick<Schemas.Notifications, "verdict" | "unread">): {
  health: Schemas.Health
  unread: number | undefined
} {
  const unread = data.unread?.length ?? 0
  const known = data.verdict.outcome === "rejected" || data.verdict.outcome === "waiting"
  return unread > 0 && !known
    ? { health: "warn", unread }
    : { health: data.verdict.health, unread: undefined }
}
