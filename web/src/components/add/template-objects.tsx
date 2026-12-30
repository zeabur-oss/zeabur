import CaretRightIcon from "~icons/ph/caret-right"
import { lazy, Suspense, useState, type ReactNode } from "react"
import { applyOperations, operations, fieldPointer } from "@/model/template-patch"
import { readDocument, writeYaml } from "@/lib/yaml"
import { Segmented } from "@/components/bits"
import { AmountInput } from "@/components/amount-input"
import { FormField } from "@/components/form-field"
import { classesUnread, StorageClassField, useStorage } from "@/components/storage-class"
import { useT, type Translate } from "@/i18n"
import { classNamed, type ProjectStorage } from "@/model/storage"
import {
  fieldLabel,
  yamlProblem,
  type Target,
  type Overrides,
  type Rendered,
} from "@/model/template-draft"
import { editableFields } from "@/model/template-objects"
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
type Change = (key: string, text: string) => void

function sectionFor(field: Field) {
  if (field.kind === "storage" || field.kind === "size") return "storage"
  if (field.kind === "nodeSelector" || field.kind === "tolerations") return "advanced"
  return "compute"
}

function editor(
  t: Translate,
  key: string,
  original: string,
  text: string,
  onEdit: Change,
  pins: string[],
  pin: (path: string, keep: boolean) => void,
) {
  const doc = readDocument(text)
  const fields = editableFields(doc)
  const name = key.split("/").at(-1) ?? key
  const kind = key.split("/").at(-2)
  const title =
    kind === "PersistentVolumeClaim"
      ? t("add.volumeName", name)
      : kind === "MariaDB"
        ? t("add.databaseName", name)
        : name
  const change = (next: string) => onEdit(key, next)
  const write = (field: Field, next: string) => {
    if (!next) doc.deleteIn(field.path)
    else doc.setIn(field.path, fieldValue(field, next))
    change(String(doc))
  }
  return {
    key,
    name,
    title,
    doc,
    fields,
    write,
    change,
    text,
    original,
    baseDoc: readDocument(original),
    pins,
    pin,
  }
}
type Editor = ReturnType<typeof editor>

function fieldValue(field: Field, next: string) {
  if (field.kind === "replicas") return Number(next)
  if (sectionFor(field) === "advanced") return JSON.parse(next)
  return next
}

type Props = {
  id: string
  project: string
  target: Target
  draft: Rendered
  overrides: Overrides
  onDone: (next: Overrides) => void
}

export function TemplateObjects({ project, target, draft, overrides, id, onDone }: Props) {
  const t = useT()
  const { raw, setRaw, change, pins, setPins, patch, setPatch, entry, texts } = useEditors(
    t,
    target,
    draft,
    overrides,
  )
  const active = raw ? entry(raw) : undefined
  const { composed, problem } = checkEditor(active, patch, t)
  const submit = () => {
    if (problem) return
    onDone(saveChanges({ overrides, draft, texts, pins, raw, composed }))
  }
  return (
    <form
      id={id}
      className="flex min-w-0 flex-col gap-4"
      onSubmit={(event) => {
        event.preventDefault()
        submit()
      }}
    >
      {active ? (
        <>
          {draft.conflicts.includes(active.key) && (
            <details>
              <summary>{t("add.previousYaml")}</summary>
              <pre className="overflow-auto" translate="no">
                {overrides[active.key].text}
              </pre>
            </details>
          )}
          <PatchMode
            active={active}
            patch={patch}
            setPatch={setPatch}
            problem={problem}
            onYaml={() => {
              if (!composed) return
              change(active.key, composed.text)
              setPins({ ...pins, [active.key]: composed.pins })
              setPatch(undefined)
            }}
          />
          {!target.yaml && patch === undefined && (
            <div className="flex flex-wrap items-center justify-between gap-2">
              <span className="type-meta break-all" translate="no">
                {active.key}
              </span>
              <Button
                size="sm"
                type="button"
                variant="ghost"
                disabled={!!problem}
                onClick={() => setRaw(undefined)}
              >
                {t("add.objectFields")}
              </Button>
            </div>
          )}
          <ObjectSource active={active} patch={patch} setPatch={setPatch} problem={problem} />
        </>
      ) : (
        <ServiceFields project={project} entries={target.keys.map(entry)} open={setRaw} />
      )}
    </form>
  )
}

function ServiceFields({
  entries,
  project,
  open,
}: {
  entries: Editor[]
  project: string
  open: (key: string) => void
}) {
  const t = useT()
  const storage = useStorage(project)
  const has = (section: string) =>
    entries.some((entry) => entry.fields.some((field) => sectionFor(field) === section))
  return (
    <>
      {has("storage") && (
        <section className="flex flex-col gap-3">
          <h3 className="text-sm font-medium">{t("tab.storage")}</h3>
          {entries.map((entry) => (
            <Storage key={entry.key} entry={entry} storage={storage} open={open} />
          ))}
        </section>
      )}
      {has("compute") && (
        <SettingsGroup title={t("form.compute")}>
          {entries.map((entry) => (
            <Fields key={entry.key} entry={entry} section="compute" />
          ))}
        </SettingsGroup>
      )}
      {has("advanced") && (
        <SettingsGroup title={t("add.advanced")}>
          {entries.map((entry) => (
            <Fields key={entry.key} entry={entry} section="advanced" />
          ))}
        </SettingsGroup>
      )}
      {entries
        .filter((e) => !e.fields.some((f) => f.kind === "storage"))
        .map((entry) => (
          <ObjectActions key={entry.key} entry={entry} open={open} />
        ))}
    </>
  )
}

function Storage({
  entry,
  storage,
  open,
}: {
  entry: Editor
  storage?: ProjectStorage
  open: (key: string) => void
}) {
  const fields = entry.fields.filter((field) => sectionFor(field) === "storage")
  if (!fields.length) return null
  return (
    <div className="flex flex-col gap-3">
      {fields.map((field) =>
        field.kind === "storage" ? (
          <Volume key={field.path.join(".")} entry={entry} field={field} storage={storage} />
        ) : (
          <ObjectField key={field.path.join(".")} entry={entry} field={field} />
        ),
      )}
      <ObjectActions entry={entry} open={open} />
    </div>
  )
}

function ObjectActions({ entry, open }: { entry: Editor; open: (key: string) => void }) {
  const t = useT()
  return (
    <div className="flex flex-wrap items-center gap-2">
      <span className="type-meta break-all" translate="no">
        {entry.key.split("/").slice(-2).join("/")}
      </span>
      <Button type="button" size="sm" variant="ghost" onClick={() => open(entry.key)}>
        {t("add.editYaml")}
      </Button>
      {(entry.text !== entry.original || entry.pins.length > 0) && (
        <Button
          type="button"
          size="sm"
          variant="ghost"
          onClick={() => {
            entry.change(entry.original)
            for (const path of entry.pins) entry.pin(path, false)
          }}
        >
          {t("add.resetObject")}
        </Button>
      )}
    </div>
  )
}
function SettingsGroup({ title, children }: { title: string; children: ReactNode }) {
  return (
    <Collapsible>
      <CollapsibleTrigger variant="disclosure">
        <CaretRightIcon aria-hidden="true" />
        {title}
      </CollapsibleTrigger>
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
  const label = [
    entry.key.includes("/PersistentVolumeClaim/") ? entry.name : undefined,
    t("storage.class"),
    field.prefix?.trim(),
  ]
    .filter(Boolean)
    .join(" ")
  const write = (next: string) => entry.write(field, next)
  if (classesUnread(storage) || (selected !== "" && classNamed(storage, selected)))
    return <StorageClassField label={label} storage={storage} value={selected} onChange={write} />
  return (
    <FormField label={label}>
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
    <div className="flex flex-col gap-1">
      <FormField label={(prefix ?? "") + fieldLabel(t, field)}>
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
      <PinSetting entry={entry} field={field} />
    </div>
  )
}
function PinSetting({ entry, field }: { entry: Editor; field: Field }) {
  const t = useT()
  const current = entry.doc.getIn(field.path)
  const path = fieldPointer(field.path)
  const original = entry.baseDoc.getIn(field.path)
  const fixed = entry.pins.includes(path) || current !== original
  if (!fixed && current == null) return null
  return (
    <button
      type="button"
      className="type-meta self-start text-secondary hover:underline"
      onClick={() => {
        entry.pin(path, !fixed)
        if (fixed) entry.write(field, original == null ? "" : String(original))
      }}
    >
      {fixed ? t("add.followTemplate") : t("add.pinValue")}
    </button>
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

function readPatch(base: string, text: string) {
  try {
    return applyOperations(base, text)
  } catch {
    return undefined
  }
}

function PatchMode({
  active,
  patch,
  setPatch,
  problem,
  onYaml,
}: {
  active: Editor
  patch?: string
  setPatch: (text?: string) => void
  problem?: string
  onYaml: () => void
}) {
  const t = useT()
  return (
    <>
      <div className="flex flex-wrap items-center justify-between gap-2">
        <Segmented
          label={active.key}
          value={patch === undefined ? "yaml" : "patch"}
          options={[
            { value: "yaml", label: t("add.fullYaml") },
            { value: "patch", label: "JSON Patch" },
          ]}
          onChange={(value) => {
            if (problem) return
            if (value === "patch") {
              setPatch(writeYaml(operations(active.original, active.text, active.pins)))
            } else onYaml()
          }}
        />
        {patch !== undefined && problem && (
          <Button type="button" size="sm" variant="ghost" onClick={() => setPatch(undefined)}>
            {t("edit.cancel")}
          </Button>
        )}
      </div>
      {patch !== undefined && <p className="type-meta text-secondary">{t("add.patchHint")}</p>}
    </>
  )
}
function checkEditor(active: Editor | undefined, patch: string | undefined, t: Translate) {
  if (!active) return {}
  const composed = patch === undefined ? undefined : readPatch(active.original, patch)
  if (patch !== undefined && !composed) return { problem: t("add.patchError") }
  return { composed, problem: yamlProblem(active.original, composed?.text ?? active.text, t) }
}
function saveChanges({
  overrides,
  draft,
  texts,
  pins,
  raw,
  composed,
}: {
  overrides: Overrides
  draft: Rendered
  texts: Record<string, string>
  pins: Record<string, string[]>
  raw?: string
  composed?: ReturnType<typeof readPatch>
}) {
  const next = { ...overrides }
  for (const [key, value] of Object.entries(texts)) {
    const { text, pins: fixed } =
      key === raw && composed ? composed : { text: value, pins: pins[key] }
    const base = draft.objects[key]
    if (text === base && draft.conflicts.includes(key)) continue
    if (!operations(base, text, fixed).length) delete next[key]
    else next[key] = { base, text, pins: fixed }
  }

  return next
}

function useEditors(t: Translate, target: Target, draft: Rendered, overrides: Overrides) {
  const [texts, setTexts] = useState(() =>
    Object.fromEntries(target.keys.map((key) => [key, draft.edits[key] ?? draft.objects[key]])),
  )
  const [raw, setRaw] = useState(target.yaml ? target.keys[0] : undefined)
  const change: Change = (key, text) => setTexts((previous) => ({ ...previous, [key]: text }))
  const [pins, setPins] = useState<Record<string, string[]>>(() =>
    Object.fromEntries(target.keys.map((k) => [k, overrides[k]?.pins ?? []])),
  )
  const [patch, setPatch] = useState<string>()
  const entry = (k: string) =>
    editor(t, k, draft.objects[k], texts[k], change, pins[k], (path, keep) =>
      setPins((prev) => ({
        ...prev,
        [k]: keep ? [...new Set([...prev[k], path])] : prev[k].filter((v) => v !== path),
      })),
    )

  return { raw, setRaw, change, pins, setPins, patch, setPatch, entry, texts }
}

function ObjectSource({
  active,
  patch,
  setPatch,
  problem,
}: {
  active: Editor
  patch?: string
  setPatch: (text: string) => void
  problem?: string
}) {
  const t = useT()
  return (
    <>
      <Suspense fallback={<p>{t("common.loading")}</p>}>
        <YamlEditor
          size="field"
          key={patch === undefined ? "object" : "patch"}
          initial={patch ?? active.text}
          label={patch === undefined ? active.key : "JSON Patch"}
          onChange={patch === undefined ? active.change : setPatch}
        />
      </Suspense>
      {problem && (
        <p className="break-words text-fail-strong" role="alert">
          {problem}
        </p>
      )}
    </>
  )
}
