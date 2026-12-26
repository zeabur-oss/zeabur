import { Link } from "@tanstack/react-router"
import type { ReactNode } from "react"
import ArrowCounterClockwiseIcon from "~icons/ph/arrow-counter-clockwise"
import DotsThreeIcon from "~icons/ph/dots-three"
import LockSimpleIcon from "~icons/ph/lock-simple"
import LockSimpleOpenIcon from "~icons/ph/lock-simple-open"
import PencilSimpleIcon from "~icons/ph/pencil-simple"
import PlugsIcon from "~icons/ph/plugs"
import TrashIcon from "~icons/ph/trash"

import type { Schemas } from "@/api/client"
import { CopyButton } from "@/components/bits"
import { GatedMenuItem, GateTip } from "@/components/gate"
import { useT } from "@/i18n"
import { createdKey, entrance } from "@/lib/created"
import { PHONE, useMedia } from "@/lib/media"
import { serviceLink } from "@/lib/place"
import { cn } from "@/lib/utils"
import { databaseOfEnv } from "@/model/connect"
import { rowState, type EnvRow } from "@/model/env-edit"
import { expands, rowValue } from "@/model/env-sources"
import { FromDatabase } from "@/routes/service/variable-connections"
import { useVariables } from "@/routes/service/variable-context"
import { VariableForm } from "@/routes/service/variable-form"
import { Masked, PendingMark, sourceWords } from "@/routes/service/variable-sources"

import { Button } from "@zeabur-oss/design-system/components/button"
import { Menu, MenuContent, MenuItem, MenuTrigger } from "@zeabur-oss/design-system/components/menu"
import { listRowVariants } from "@zeabur-oss/design-system/variants/list-row"

/** One line of a group: a name, its value, and what can be done with it. */
export function Line({
  name,
  value,
  actions,
  className,
}: {
  name: ReactNode
  value: ReactNode
  actions?: ReactNode
  className?: string
}) {
  return (
    <li
      className={cn(
        listRowVariants(),
        "grid grid-cols-variable-phone gap-y-0.5 sm:grid-cols-variable",
        className,
      )}
    >
      <span className="flex min-w-0 flex-col">{name}</span>
      <span className="flex min-w-0 flex-wrap items-center gap-x-3 gap-y-0.5 text-secondary max-sm:row-start-2">
        {value}
      </span>
      <span className="flex items-center gap-1.5 max-sm:row-span-2">{actions}</span>
    </li>
  )
}

export function Name({ children, struck }: { children: string; struck?: boolean }) {
  return (
    <span
      className={cn(
        "min-w-0 type-mono font-medium break-all",
        struck ? "text-tertiary line-through" : "text-main",
      )}
      translate="no"
    >
      {children}
    </span>
  )
}

export function Value({ children, struck }: { children: string; struck?: boolean }) {
  return (
    <span
      className={cn(
        "max-w-full min-w-0 type-mono max-sm:line-clamp-2 max-sm:break-all sm:truncate",
        struck && "text-tertiary line-through",
      )}
      translate="no"
      title={children}
    >
      {children}
    </span>
  )
}

/** A variable that is about to go, with a way back. */
function RemovedLine({
  container,
  name,
  value,
}: {
  container: string
  name: string
  value?: string
}) {
  const t = useT()
  const { editor } = useVariables()
  return (
    <Line
      name={<Name struck>{name}</Name>}
      value={
        <>
          {value ? <Value struck>{value}</Value> : null}
          <span className="text-xs text-fail-strong">{t("vars.state.removed")}</span>
        </>
      }
      actions={
        <Button variant="ghost" onClick={() => editor.undo(container, name)}>
          <ArrowCounterClockwiseIcon aria-hidden="true" data-icon="inline-start" />
          {t("vars.undo")}
        </Button>
      }
    />
  )
}

/** The dot of a row that is not saved yet. */
function Unsaved({ state }: { state: "added" | "changed" }) {
  const t = useT()
  const label = t(`vars.state.${state}`)
  return (
    <span title={label} className="size-2 shrink-0 rounded-full bg-progress">
      <span className="sr-only">{label}</span>
    </span>
  )
}

/** A variable of the service itself, or one that reads a key: shown, being edited, or removed. */
export function VariableRow({ row }: { row: EnvRow }) {
  const { editor } = useVariables()
  if (row.removed && row.was)
    return (
      <RemovedLine
        container={row.container}
        name={row.was.name}
        value={row.was.value || undefined}
      />
    )
  if (editor.openId === row.id) return <VariableForm row={row} />
  return <ShownRow row={row} />
}

function ShownRow({ row }: { row: EnvRow }) {
  const t = useT()
  const { service, editor, editable, multi } = useVariables()
  const state = rowState(row)
  const problem = editor.problems.get(row.id)
  const known = useRowValue(row)
  return (
    <Line
      className={entrance(createdKey.env({ kind: service.kind, name: service.name }, row.name))}
      name={
        <>
          <span className="flex min-w-0 items-center gap-2">
            {state === "added" || state === "changed" ? <Unsaved state={state} /> : null}
            <Name>{row.name || "="}</Name>
          </span>
          {problem ? (
            <span className="text-xs text-fail-strong">{t(`vars.problem.${problem}`)}</span>
          ) : null}
          {multi && !row.was ? (
            <span className="text-xs text-tertiary" translate="no">
              {row.container}
            </span>
          ) : null}
        </>
      }
      value={<RowValue row={row} known={known} />}
      actions={
        <>
          <Pending env={useEnvOf(row)} />
          {known ? <CopyButton value={known} of={row.name} /> : null}
          {editable ? <RowActions row={row} known={known} /> : null}
        </>
      }
    />
  )
}

/** The row's `env` entry in the cluster. */
function useEnvOf(row: EnvRow): Schemas.EnvVar | undefined {
  const { service } = useVariables()
  return service.containers
    .find((c) => c.name === row.container)
    ?.env.find((env) => env.name === row.was?.name)
}

/** What a row holds, when it may be shown: a value moved into a Secret no longer is. */
function useRowValue(row: EnvRow): string | undefined {
  const { valueOf } = useVariables()
  return row.moved ? undefined : rowValue(row, valueOf)
}

const Pending = ({ env }: { env?: Schemas.EnvVar }) =>
  env?.pendingRestart ? <PendingMark pending={env.pendingRestart} /> : null

/** The Secret a row moves into, or the key it reads when that has another name. */
function ReadsKey({ row }: { row: EnvRow }) {
  const t = useT()
  if (!row.from || (!row.moved && row.from.key === row.name)) return null
  return (
    <span className="min-w-0 truncate text-xs text-tertiary">
      {row.moved ? sourceWords(t, row.from) : t("vars.keyNamed", row.from.key)}
    </span>
  )
}

function RowValue({ row, known }: { row: EnvRow; known?: string }) {
  const t = useT()
  const { project, service, databases, targetsOf } = useVariables()
  const env = useEnvOf(row)
  const siblings = service.containers.find((c) => c.name === row.container)?.env ?? []
  const database = env ? databaseOfEnv(env, siblings, databases) : undefined
  const targets = rowState(row) === "same" ? targetsOf(row.container, row.name) : []
  return (
    <>
      {known === undefined ? <Masked /> : <Value>{known}</Value>}
      <ReadsKey row={row} />
      {database ? <FromDatabase project={project} database={database} /> : null}
      {targets.map((target) => (
        <Link
          key={target.name}
          {...serviceLink(project, target)}
          className="type-meta text-secondary hover:text-main hover:underline"
        >
          {t("vars.goTo", target.name)}
        </Link>
      ))}
    </>
  )
}

/** What changes a row: two buttons beside its menu, or on a phone the first and last item in it. */
function useRowEdits(row: EnvRow) {
  const t = useT()
  const { editor, openObject } = useVariables()
  const kept = row.moved ? undefined : row.from
  return {
    edit: () => (kept ? openObject(kept) : editor.open(row.id)),
    editLabel: t("vars.editNamed", row.name),
    editHint: kept ? t("vars.editThere") : undefined,
    remove: () => editor.remove(row),
    removeLabel: t("edit.remove", row.name),
  }
}

function RowActions({ row, known }: { row: EnvRow; known?: string }) {
  const { change } = useVariables()
  const phone = useMedia(PHONE)
  const { edit, editLabel, editHint, remove, removeLabel } = useRowEdits(row)
  if (phone) return <RowMenu row={row} known={known} edits />
  return (
    <>
      <GateTip gate={change}>
        <Button
          variant="ghost"
          icon
          aria-label={editLabel}
          title={editHint ?? editLabel}
          onClick={edit}
        >
          <PencilSimpleIcon aria-hidden="true" />
        </Button>
      </GateTip>
      <GateTip gate={change}>
        <Button variant="ghost" icon aria-label={removeLabel} title={removeLabel} onClick={remove}>
          <TrashIcon aria-hidden="true" />
        </Button>
      </GateTip>
      <RowMenu row={row} known={known} />
    </>
  )
}

function EditItem({ row }: { row: EnvRow }) {
  const { change } = useVariables()
  const { edit, editLabel, editHint } = useRowEdits(row)
  return (
    <GatedMenuItem gate={change} onClick={edit}>
      <PencilSimpleIcon aria-hidden="true" />
      {editHint ?? editLabel}
    </GatedMenuItem>
  )
}

function RemoveItem({ row }: { row: EnvRow }) {
  const { change } = useVariables()
  const { remove, removeLabel } = useRowEdits(row)
  return (
    <GatedMenuItem gate={change} tone="destructive" onClick={remove}>
      <TrashIcon aria-hidden="true" />
      {removeLabel}
    </GatedMenuItem>
  )
}

function MoreButton({ name }: { name: string }) {
  const t = useT()
  return (
    <MenuTrigger
      render={<Button variant="ghost" icon aria-label={t("connect.actionsFor", name)} />}
    >
      <DotsThreeIcon aria-hidden="true" />
    </MenuTrigger>
  )
}

function DisconnectItem({ container, name }: { container: string; name: string }) {
  const t = useT()
  const { change, disconnect } = useVariables()
  return (
    <GatedMenuItem gate={change} onClick={() => disconnect(container, name)}>
      <PlugsIcon aria-hidden="true" />
      {t("connect.disconnect")}
    </GatedMenuItem>
  )
}

function RowMenu({ row, known, edits }: { row: EnvRow; known?: string; edits?: boolean }) {
  const { service, databases } = useVariables()
  const env = useEnvOf(row)
  const siblings = service.containers.find((c) => c.name === row.container)?.env ?? []
  return (
    <Menu>
      <MoreButton name={row.name} />
      <MenuContent align="end">
        {edits ? <EditItem row={row} /> : null}
        <MoveItem row={row} known={known} />
        {env && databaseOfEnv(env, siblings, databases) ? (
          <DisconnectItem container={row.container} name={env.name} />
        ) : null}
        {edits ? <RemoveItem row={row} /> : null}
      </MenuContent>
    </Menu>
  )
}

/** Moves the row's value into a Secret key, or a row that reads a key back into the service. */
function MoveItem({ row, known }: { row: EnvRow; known?: string }) {
  const t = useT()
  const { editor, change, askMove } = useVariables()
  const value = row.moved ? row.value : known
  const why =
    value === undefined ? t("vars.moveHidden") : expands(value) ? t("vars.moveExpands") : undefined
  const Icon = row.from ? LockSimpleOpenIcon : LockSimpleIcon
  const label = t(row.from ? "vars.moveBack" : "vars.moveToSecret")
  if (why)
    return (
      <MenuItem disabled description={why}>
        <Icon aria-hidden="true" />
        {label}
      </MenuItem>
    )
  return (
    <GatedMenuItem
      gate={change}
      onClick={() => (row.from ? editor.move(row.id, undefined) : askMove(row.id))}
    >
      <Icon aria-hidden="true" />
      {label}
    </GatedMenuItem>
  )
}

/** A variable the list does not edit: a database's, or one the system provides. */
export function GivenRow({ container, env }: { container: string; env: Schemas.EnvVar }) {
  const t = useT()
  const { project, service, editor, databases, valueOf, editable } = useVariables()
  if (editor.isGoing(container, env.name))
    return <RemovedLine container={container} name={env.name} />
  const siblings = service.containers.find((c) => c.name === container)?.env ?? []
  const database = databaseOfEnv(env, siblings, databases)
  const { kind, name, key } = env.source
  const read = (kind === "Secret" || kind === "ConfigMap") && name && key
  const value = read ? valueOf({ kind, name, key }) : undefined
  return (
    <Line
      name={<Name>{env.name}</Name>}
      value={
        <>
          {value !== undefined ? <Value>{value}</Value> : read ? <Masked /> : null}
          {read ? null : <span className="type-body">{sourceWords(t, env.source)}</span>}
          {database ? (
            <FromDatabase
              project={project}
              database={database}
              detail={sourceWords(t, env.source)}
            />
          ) : null}
        </>
      }
      actions={
        <>
          <Pending env={env} />
          {value ? <CopyButton value={value} of={env.name} /> : null}
          {database && editable ? (
            <Menu>
              <MoreButton name={env.name} />
              <MenuContent align="end">
                <DisconnectItem container={container} name={env.name} />
              </MenuContent>
            </Menu>
          ) : null}
        </>
      }
    />
  )
}
