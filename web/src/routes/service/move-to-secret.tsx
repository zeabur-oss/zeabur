import { useQuery } from "@tanstack/react-query"
import { useState } from "react"
import LockSimpleIcon from "~icons/ph/lock-simple"
import LockSimpleOpenIcon from "~icons/ph/lock-simple-open"

import * as zeabur from "@/api/zeabur"
import { useT, type Translate } from "@/i18n"
import type { EnvRow, KeyRef } from "@/model/env-edit"
import { expands, moveTarget } from "@/model/env-sources"
import { Button } from "@zeabur-oss/design-system/components/button"
import {
  Dialog,
  DialogBody,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "@zeabur-oss/design-system/components/dialog"
import { Input } from "@zeabur-oss/design-system/components/input"
import { Select } from "@zeabur-oss/design-system/components/select"
import { Tooltip } from "@zeabur-oss/design-system/components/tooltip"

const NEW = "\u0000new"

/** Moves a row's value into a Secret key, or a row that reads a key back into `env`. */
export function MoveButton({
  row,
  project,
  secrets,
  suggested,
  taken,
  known,
  onMove,
}: {
  row: EnvRow
  project: string
  /** The project's Secrets. */
  secrets: string[]
  /** The name offered for a new Secret. */
  suggested: string
  /** Keys another variable reads or another edit writes. */
  taken: readonly KeyRef[]
  /** The value moving back, when known. */
  known: string | undefined
  onMove: (from: KeyRef | undefined) => void
}) {
  const t = useT()
  const [open, setOpen] = useState(false)
  const name = row.name.trim() || row.was?.name || ""
  const value = row.from ? known : row.value
  const blocked =
    value === undefined ? t("vars.moveHidden") : expands(value) ? t("vars.moveExpands") : undefined
  const label = row.from ? t("vars.moveBack", name) : t("vars.moveToSecret", name)
  const button = (
    <Button
      variant="muted"
      size="icon-xs"
      aria-label={label}
      disabled={blocked !== undefined}
      onClick={() => (row.from ? onMove(undefined) : setOpen(true))}
    >
      {row.from ? <LockSimpleIcon aria-hidden="true" /> : <LockSimpleOpenIcon aria-hidden="true" />}
    </Button>
  )
  return (
    <>
      <Tooltip content={blocked ?? label}>
        {blocked ? <span tabIndex={0}>{button}</span> : button}
      </Tooltip>
      {open ? (
        <MoveDialog
          project={project}
          variable={name}
          secrets={secrets}
          suggested={suggested}
          taken={taken}
          onClose={() => setOpen(false)}
          onMove={(from) => {
            setOpen(false)
            onMove(from)
          }}
        />
      ) : null}
    </>
  )
}

function MoveDialog({
  project,
  variable,
  secrets,
  suggested,
  taken,
  onClose,
  onMove,
}: {
  project: string
  variable: string
  secrets: string[]
  suggested: string
  taken: readonly KeyRef[]
  onClose: () => void
  onMove: (from: KeyRef) => void
}) {
  const t = useT()
  const [choice, setChoice] = useState(secrets[0] ?? NEW)
  const [fresh, setFresh] = useState(secrets.includes(suggested) ? "" : suggested)
  const [key, setKey] = useState(variable)
  const [tried, setTried] = useState(false)
  const isNew = choice === NEW
  const held = useHeldKeys(project, isNew ? undefined : choice)
  const target = moveTarget({
    name: isNew ? fresh : choice,
    key,
    secrets,
    isNew,
    held: held.keys,
    taken,
  })
  const shown = tried ? target : undefined
  return (
    <Dialog open onOpenChange={(next) => (next ? undefined : onClose())}>
      <DialogContent>
        <DialogHeader closeLabel={t("common.close")}>
          <DialogTitle>{t("vars.moveToSecret", variable)}</DialogTitle>
          <DialogDescription>{t("vars.moveLead")}</DialogDescription>
        </DialogHeader>
        <DialogBody>
          <form
            id="move-to-secret"
            className="flex flex-col gap-3"
            onSubmit={(event) => {
              event.preventDefault()
              setTried(true)
              if (target.ref) onMove(target.ref)
            }}
          >
            <div className="flex flex-col gap-1 text-xs">
              <span aria-hidden="true">{t("vars.moveSecret")}</span>
              <Select
                size="sm"
                aria-label={t("vars.moveSecret")}
                value={choice}
                onValueChange={setChoice}
                items={[
                  ...secrets.map((name) => ({ value: name, label: name })),
                  { value: NEW, label: t("vars.moveNew") },
                ]}
              />
              <HeldNote note={held.note} />
            </div>
            {isNew ? (
              <Field
                label={t("vars.moveNewName")}
                value={fresh}
                onChange={setFresh}
                error={nameError(t, shown)}
              />
            ) : null}
            <Field
              label={t("vars.moveKey")}
              value={key}
              onChange={setKey}
              error={keyError(t, shown)}
            />
          </form>
        </DialogBody>
        <DialogFooter>
          <Button variant="ghost" size="sm" onClick={onClose}>
            {t("edit.cancel")}
          </Button>
          <Button size="sm" type="submit" form="move-to-secret" disabled={held.note !== undefined}>
            {t("vars.moveConfirm")}
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  )
}

function Field({
  label,
  value,
  error,
  onChange,
}: {
  label: string
  value: string
  error?: string
  onChange: (value: string) => void
}) {
  return (
    <label className="flex flex-col gap-1 text-xs">
      {label}
      <Input
        size="sm"
        mono
        value={value}
        aria-invalid={error !== undefined}
        onChange={(event) => onChange(event.target.value)}
      />
      {error ? <span className="text-fail-strong">{error}</span> : null}
    </label>
  )
}

/** The keys Secret `name` holds, read without showing their values, and what to say until then. */
function useHeldKeys(project: string, name: string | undefined) {
  const query = useQuery({
    queryKey: ["secret-keys", project, name],
    queryFn: async () =>
      Object.keys((await zeabur.revealSecret(project, name ?? "", { cache: "no-store" })).values),
    enabled: name !== undefined,
    gcTime: 0,
    staleTime: 0,
  })
  const waiting = name !== undefined && query.data === undefined
  const note = waiting
    ? query.isError
      ? { failed: true, text: "vars.moveUnread" as const }
      : { failed: false, text: "vars.moveReading" as const }
    : undefined
  return { keys: name === undefined ? undefined : query.data, note }
}

function HeldNote({ note }: { note: ReturnType<typeof useHeldKeys>["note"] }) {
  const t = useT()
  if (!note) return null
  return <span className={note.failed ? "text-fail-strong" : "text-tertiary"}>{t(note.text)}</span>
}

type Shown = ReturnType<typeof moveTarget> | undefined

const nameError = (t: Translate, shown: Shown) =>
  shown?.badName ? t("vars.badSecretName") : shown?.nameTaken ? t("vars.secretExists") : undefined

const keyError = (t: Translate, shown: Shown) =>
  shown?.badKey ? t("vars.badKey") : shown?.keyTaken ? t("vars.keyTaken") : undefined
