import { useState } from "react"
import LockSimpleIcon from "~icons/ph/lock-simple"
import LockSimpleOpenIcon from "~icons/ph/lock-simple-open"

import { useT, type Translate } from "@/i18n"
import type { EnvRow, KeyRef } from "@/model/env-edit"
import { moveTarget } from "@/model/env-sources"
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
  secrets,
  suggested,
  taken,
  known,
  onMove,
}: {
  row: EnvRow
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
  if (row.from) {
    const label = t("vars.moveBack", name)
    const button = (
      <Button
        variant="muted"
        size="icon-xs"
        aria-label={label}
        disabled={known === undefined}
        onClick={() => onMove(undefined)}
      >
        <LockSimpleIcon aria-hidden="true" />
      </Button>
    )
    return (
      <Tooltip content={known === undefined ? t("vars.moveHidden") : label}>
        {known === undefined ? <span tabIndex={0}>{button}</span> : button}
      </Tooltip>
    )
  }
  const label = t("vars.moveToSecret", name)
  return (
    <>
      <Tooltip content={label}>
        <Button variant="muted" size="icon-xs" aria-label={label} onClick={() => setOpen(true)}>
          <LockSimpleOpenIcon aria-hidden="true" />
        </Button>
      </Tooltip>
      {open ? (
        <MoveDialog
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
  variable,
  secrets,
  suggested,
  taken,
  onClose,
  onMove,
}: {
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
  const target = moveTarget(isNew ? fresh : choice, key, isNew, taken)
  const shown = tried ? target : { badName: false, badKey: false, keyTaken: false }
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
            </div>
            {isNew ? (
              <Field
                label={t("vars.moveNewName")}
                value={fresh}
                onChange={setFresh}
                error={shown.badName ? t("vars.badSecretName") : undefined}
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
          <Button size="sm" type="submit" form="move-to-secret">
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

const keyError = (t: Translate, shown: { badKey: boolean; keyTaken: boolean }) =>
  shown.badKey ? t("vars.badKey") : shown.keyTaken ? t("vars.keyTaken") : undefined
