import { lazy, Suspense, useState, type ReactNode } from "react"
import { parseDocument } from "yaml"
import { AmountInput } from "@/components/amount-input"
import { FormField } from "@/components/form-field"
import { classesRefused, StorageClassField, useStorage } from "@/components/storage-class"
import { useT, type Translate } from "@/i18n"
import { classNamed, type ProjectStorage } from "@/model/storage"
import { editableFields, storageEdits } from "@/model/template-objects"
import { Button } from "@zeabur-oss/design-system/components/button"
import {
  Collapsible,
  CollapsibleContent,
  CollapsibleTrigger,
} from "@zeabur-oss/design-system/components/collapsible"
import { Input } from "@zeabur-oss/design-system/components/input"

const YamlEditor = lazy(() =>
  import("@/components/yaml-editor").then((m) => ({ default: m.YamlEditor })),
)

type Field = ReturnType<typeof editableFields>[number]
type Change = (key: string, text: string, notes: string[], invalid: boolean) => void

function sectionFor(field: Field) {
  if (field.kind === "storage") return "storage"
  if (field.kind === "nodeSelector" || field.kind === "tolerations") return "advanced"
  return "compute"
}

function editor(t: Translate, key: string, original: string, text: string, onEdit: Change) {
  const doc = parseDocument(text)
  const fields = editableFields(doc)
  const name = key.split("/").at(-1) ?? key
  const kind = key.split("/").at(-2)
  const title =
    kind === "PersistentVolumeClaim"
      ? t("add.volumeName", name)
      : kind === "MariaDB"
        ? t("add.databaseName", name)
        : name
  const change = (next: string) => {
    const notes = storageEdits(original, next).map(({ prefix, value }) =>
      t("add.storageReview", [title, prefix?.trim()].filter(Boolean).join(" "), value),
    )
    onEdit(
      key,
      next,
      notes.length
        ? notes
        : [t("add.objectReview", title === name ? [kind, name].join(" ") : title)],
      parseDocument(next).errors.length > 0,
    )
  }
  const write = (field: Field, next: string) => {
    if (!next) doc.deleteIn(field.path)
    else doc.setIn(field.path, fieldValue(field, next))
    change(String(doc))
  }
  return { key, name, title, doc, fields, write, change, text, original }
}
type Editor = ReturnType<typeof editor>

function fieldValue(field: Field, next: string) {
  if (field.kind === "replicas") return Number(next)
  if (sectionFor(field) === "advanced") return JSON.parse(next)
  return next
}

export function TemplateObjects({
  project,
  objects,
  edits,
  onEdit,
  onBack,
}: {
  project: string
  objects: Record<string, string>
  edits: Record<string, string>
  onEdit: Change
  onBack: () => void
}) {
  const t = useT()
  const storage = useStorage(project)
  const entries = Object.entries(objects).map(([key, original]) =>
    editor(t, key, original, edits[key] ?? original, onEdit),
  )
  const [raw, setRaw] = useState<string>()
  const active = entries.find((e) => e.key === raw)
  if (active)
    return (
      <div className="flex flex-col gap-3">
        <div className="flex flex-wrap items-center justify-between gap-2">
          <span translate="no" className="type-meta break-all">
            {active.key}
          </span>
          <Button
            type="button"
            variant="ghost"
            size="sm"
            disabled={!!active.doc.errors.length}
            onClick={() => setRaw(undefined)}
          >
            {t("add.objectFields")}
          </Button>
        </div>
        <Suspense>
          <YamlEditor
            size="field"
            initial={active.text}
            label={active.key}
            onChange={active.change}
          />
        </Suspense>
        {active.doc.errors[0] && (
          <p role="alert" className="text-fail-strong">
            {active.doc.errors[0].message}
            <Button
              type="button"
              variant="ghost"
              size="sm"
              onClick={() => {
                active.change(active.original)
                setRaw(undefined)
              }}
            >
              {t("add.resetObject")}
            </Button>
          </p>
        )}
      </div>
    )
  const volumes = entries.flatMap((entry) =>
    entry.fields
      .filter((f) => f.kind === "storage")
      .map((field) => (
        <Volume
          key={entry.key + field.path.join(".")}
          entry={entry}
          field={field}
          storage={storage}
        />
      )),
  )
  return (
    <div className="flex flex-col gap-4">
      {volumes.length > 0 && (
        <section className="flex flex-col gap-4">
          <h3 className="text-sm font-medium">{t("tab.storage")}</h3>
          {volumes}
        </section>
      )}
      {entries.some((e) => e.fields.some((f) => sectionFor(f) === "compute")) && (
        <SettingsGroup title={t("form.compute")}>
          {entries.map((entry) => (
            <Fields key={entry.key} entry={entry} section="compute" />
          ))}
        </SettingsGroup>
      )}
      <SettingsGroup title={t("add.advanced")}>
        {entries.map((entry) => (
          <section key={entry.key} className="flex flex-col gap-2">
            <div className="flex flex-wrap items-center gap-2">
              <span translate="no" className="type-meta break-all">
                {entry.key}
              </span>
              <Button type="button" size="sm" variant="ghost" onClick={() => setRaw(entry.key)}>
                {t("add.editYaml")}
              </Button>
            </div>
            <Fields entry={entry} section="advanced" />
          </section>
        ))}
      </SettingsGroup>
      {entries
        .filter((e) => e.text !== e.original)
        .map((entry) => (
          <div key={entry.key} className="flex flex-wrap items-center justify-between gap-2">
            <span className="type-meta break-all">{t("add.objectReview", entry.title)}</span>
            <Button
              type="button"
              variant="ghost"
              size="sm"
              onClick={() => entry.change(entry.original)}
            >
              {t("add.resetObject")}
            </Button>
          </div>
        ))}
      <Button type="button" size="sm" variant="ghost" className="self-start" onClick={onBack}>
        {Object.keys(edits).length ? t("add.resetObjects") : t("add.backInputs")}
      </Button>
    </div>
  )
}

function SettingsGroup({ title, children }: { title: string; children: ReactNode }) {
  return (
    <Collapsible>
      <CollapsibleTrigger variant="disclosure">{title}</CollapsibleTrigger>
      <CollapsibleContent>
        <div className="flex flex-col gap-4 pt-3">{children}</div>
      </CollapsibleContent>
    </Collapsible>
  )
}

function Volume({
  entry,
  field,
  storage,
}: {
  entry: Editor
  field: Field
  storage?: ProjectStorage
}) {
  const t = useT()
  const value = entry.doc.getIn(field.path)
  const selected = typeof value === "string" ? value : undefined
  const label = [entry.title, field.prefix?.trim()].filter(Boolean).join(" ")
  const write = (next: string) => entry.write(field, next)
  if (classesRefused(storage) || (selected !== "" && classNamed(storage, selected)))
    return <StorageClassField label={label} storage={storage} value={selected} onChange={write} />
  return (
    <FormField label={label} hint={t("storage.class")}>
      <Input size="sm" value={selected ?? ""} onChange={(e) => write(e.target.value)} />
    </FormField>
  )
}

function Fields({ entry, section }: { entry: Editor; section: "compute" | "advanced" }) {
  const fields = entry.fields.filter((f) => sectionFor(f) === section)
  if (!fields.length) return null
  return (
    <section className="flex flex-col gap-3">
      {section === "compute" && <h4 className="text-sm font-medium">{entry.title}</h4>}
      <div className="grid gap-3 sm:grid-cols-2">
        {fields.map((field) => (
          <ObjectField key={field.path.join(".")} entry={entry} field={field} />
        ))}
      </div>
    </section>
  )
}

function ObjectField({ entry, field }: { entry: Editor; field: Field }) {
  const t = useT()
  const current = entry.doc.getIn(field.path)
  const write = (text: string) => entry.write(field, text)
  const { kind, prefix } = field
  if (kind === "nodeSelector" || kind === "tolerations")
    return (
      <FormField label={kind + " (JSON)"}>
        <StructuredInput value={current == null ? "" : JSON.stringify(current)} write={write} />
      </FormField>
    )
  const value = current == null ? "" : String(current)
  if (kind === "storage") return null
  return (
    <FormField label={(prefix ?? "") + t(`form.${kind}`)}>
      {kind === "replicas" ? (
        <Input
          size="sm"
          type="number"
          min={0}
          value={value}
          onChange={(e) => write(e.target.value)}
        />
      ) : (
        <AmountInput
          value={value}
          dimension={kind.startsWith("cpu") ? "cpu" : "bytes"}
          onChange={write}
        />
      )}
    </FormField>
  )
}
function StructuredInput({ value, write }: { value: string; write: (s: string) => void }) {
  const [draft, setDraft] = useState<string>()
  return (
    <Input
      size="sm"
      value={draft ?? value}
      placeholder={value || "{}"}
      onChange={(event) => {
        const next = event.target.value
        try {
          write(next)
          setDraft(undefined)
          event.target.setCustomValidity("")
        } catch (error) {
          setDraft(next)
          event.target.setCustomValidity(String(error))
        }
      }}
    />
  )
}
