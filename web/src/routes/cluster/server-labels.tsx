// The labels people give a server. Services choose servers by them.
import { useMutation } from "@tanstack/react-query"
import { useState } from "react"
import PlusIcon from "~icons/ph/plus"
import XIcon from "~icons/ph/x"

import type { Schemas } from "@/api/client"
import { nodesQuery, refresh } from "@/api/queries"
import { changeLabels } from "@/api/reservation"
import { TrimmedInput } from "@/components/form-field"
import { FormDrawer, ReviewFooter, ReviewForm } from "@/components/plan/plan-drawer"
import { Problem } from "@/components/problem"
import { useT } from "@/i18n"
import {
  labelChange,
  labelProblem,
  labelsElsewhere,
  labelText,
  type LabelRow,
} from "@/model/reservation"
import { Button } from "@zeabur-oss/design-system/components/button"

const after = (rows: LabelRow[]) => Math.max(-1, ...rows.map(({ id }) => id)) + 1

export function LabelsDrawer({
  node,
  servers,
  onClose,
}: {
  node: Schemas.NodeView
  servers: Schemas.NodeView[]
  onClose: () => void
}) {
  const t = useT()
  const [now] = useState(node.labels)
  const [rows, setRows] = useState<LabelRow[]>(() => {
    const labels = Object.entries(now).map(([key, value], id) => ({ id, key, value }))
    return labels.length > 0 ? labels : [{ id: 0, key: "", value: "" }]
  })
  const [tried, setTried] = useState(false)
  const change = labelChange(now, rows)
  const changed = change.remove.length > 0 || Object.keys(change.set).length > 0
  const save = useMutation({
    mutationFn: () => changeLabels(node.name, change),
    onSuccess: onClose,
    onSettled: () => void refresh(nodesQuery),
  })
  const submit = () => {
    if (rows.some((row) => labelProblem(row, rows))) return setTried(true)
    if (changed && !save.isPending) save.mutate()
  }
  const add = (key = "", value = "") =>
    setRows([
      ...(key ? rows.filter((row) => row.key || row.value) : rows),
      { id: after(rows), key, value },
    ])
  return (
    <FormDrawer
      title={t("labels.of", node.name)}
      description={t("labels.lead")}
      onClose={onClose}
      footer={
        <ReviewFooter
          onCancel={onClose}
          onReview={submit}
          disabled={!changed || save.isPending}
          label={t("labels.save")}
        />
      }
    >
      <ReviewForm onReview={submit}>
        <Elsewhere
          labels={labelsElsewhere(
            servers.filter((other) => other.name !== node.name),
            rows,
          )}
          onAdd={add}
        />
        <div className="flex flex-col gap-2">
          <div className="flex gap-2 pr-10 text-sm font-medium text-main" aria-hidden="true">
            <span className="flex-1">{t("labels.key")}</span>
            <span className="flex-1">{t("labels.value")}</span>
          </div>
          {rows.map((row, index) => (
            <Row
              key={row.id}
              row={row}
              n={index + 1}
              problem={tried || row.key ? labelProblem(row, rows) : undefined}
              onChange={(next) => setRows(rows.map((old) => (old.id === row.id ? next : old)))}
              onRemove={() => setRows(rows.filter((old) => old.id !== row.id))}
            />
          ))}
          <p className="type-meta text-secondary">{t("labels.example")}</p>
        </div>
        <Button
          type="button"
          variant="outline"
          size="sm"
          className="self-start"
          onClick={() => add()}
        >
          {t("labels.add")}
        </Button>
        {save.isError ? <Problem error={save.error} /> : null}
      </ReviewForm>
    </FormDrawer>
  )
}

function Elsewhere({
  labels,
  onAdd,
}: {
  labels: [string, string][]
  onAdd: (key: string, value: string) => void
}) {
  const t = useT()
  if (labels.length === 0) return null
  return (
    <section aria-label={t("labels.elsewhere")} className="flex flex-col gap-2">
      <h3 className="text-sm font-medium text-main">{t("labels.elsewhere")}</h3>
      <div className="flex max-h-40 flex-wrap gap-2 overflow-y-auto">
        {labels.map(([key, value]) => {
          const text = labelText(key, value)
          return (
            <Button
              key={text}
              type="button"
              variant="outline"
              size="xs"
              aria-label={t("labels.addOne", text)}
              onClick={() => onAdd(key, value)}
            >
              <PlusIcon aria-hidden="true" data-icon="inline-start" />
              <span className="type-mono" translate="no">
                {text}
              </span>
            </Button>
          )
        })}
      </div>
    </section>
  )
}

function Row({
  row,
  n,
  problem,
  onChange,
  onRemove,
}: {
  row: LabelRow
  n: number
  problem: ReturnType<typeof labelProblem>
  onChange: (row: LabelRow) => void
  onRemove: () => void
}) {
  const t = useT()
  const note = problem ? `label-problem-${row.id}` : undefined
  const field = { mono: true, size: "sm", autoComplete: "off", spellCheck: false } as const
  return (
    <div className="flex flex-col gap-1">
      <div className="flex items-center gap-2">
        <TrimmedInput
          {...field}
          aria-label={t("labels.keyOf", n)}
          aria-invalid={problem !== undefined && problem !== "value"}
          aria-describedby={note}
          placeholder="disk"
          value={row.key}
          onValue={(key) => onChange({ ...row, key })}
        />
        <TrimmedInput
          {...field}
          aria-label={t("labels.valueOf", n)}
          aria-invalid={problem === "value"}
          aria-describedby={note}
          placeholder="ssd"
          value={row.value}
          onValue={(value) => onChange({ ...row, value })}
        />
        <Button
          type="button"
          variant="ghost"
          size="icon-sm"
          aria-label={t("labels.remove", n)}
          onClick={onRemove}
        >
          <XIcon aria-hidden="true" />
        </Button>
      </div>
      {problem ? (
        <p id={note} role="alert" className="type-meta text-fail-strong">
          {t(`labels.problem.${problem}`)}
        </p>
      ) : null}
    </div>
  )
}
