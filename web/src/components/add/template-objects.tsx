import { useState } from "react"
import { parseDocument } from "yaml"
import { useT } from "@/i18n"
import { FormField } from "@/components/form-field"
import { Button } from "@zeabur-oss/design-system/components/button"
import { Input } from "@zeabur-oss/design-system/components/input"

import { editableFields } from "@/model/template-objects"

export function TemplateObjects({
  objects,
  edits,
  onEdit,
}: {
  objects: Record<string, string>
  edits: Record<string, string>
  onEdit: (key: string, text: string) => void
}) {
  const groups = new Map<string, [string, string][]>()
  for (const entry of Object.entries(objects)) {
    const name = entry[0].split("/").at(-1) ?? entry[0]
    const group = groups.get(name) ?? []
    group.push(entry)
    groups.set(name, group)
  }
  return (
    <div className="flex min-w-0 flex-col gap-3">
      {Array.from(groups, ([name, items]) => (
        <section key={name}>
          <h4 className="mb-1 break-all font-medium" translate="no">
            {name}
          </h4>
          {items.map(([key, original]) => (
            <details className="min-w-0 border-t border-main py-2" key={key}>
              <summary className="cursor-pointer break-all text-sm" translate="no">
                {key.slice(0, key.lastIndexOf("/"))}
                {edits[key] !== undefined ? " *" : ""}
              </summary>
              <ObjectForm
                original={original}
                text={edits[key] ?? original}
                change={(text) => onEdit(key, text)}
              />
            </details>
          ))}
        </section>
      ))}
    </div>
  )
}

function ObjectForm({
  original,
  text,
  change,
}: {
  original: string
  text: string
  change: (value: string) => void
}) {
  const t = useT()
  const [raw, setRaw] = useState(false)
  const doc = parseDocument(text)
  const error = doc.errors[0]
  const fields = editableFields(doc)
  return (
    <div className="mt-2 flex min-w-0 flex-col gap-2">
      <div className="flex gap-2">
        <Button type="button" variant="ghost" size="sm" onClick={() => setRaw(!raw)}>
          {raw ? t("add.objectFields") : t("add.editYaml")}
        </Button>
        {text !== original && (
          <Button type="button" variant="ghost" size="sm" onClick={() => change(original)}>
            {t("add.resetObject")}
          </Button>
        )}
      </div>
      {raw || error || !fields.length ? (
        <textarea
          aria-label={t("add.editYaml")}
          className="min-h-64 w-full rounded border border-main p-2 font-mono text-xs"
          spellCheck={false}
          value={text}
          onChange={(e) => change(e.target.value)}
        />
      ) : (
        fields.map(({ path, label, number, yaml }) => {
          const current: unknown = doc.getIn(path)
          const value = current == null ? "" : yaml ? JSON.stringify(current) : String(current)
          const write = (next: string) => {
            if (next === "") doc.deleteIn(path)
            else doc.setIn(path, number ? Number(next) : yaml ? JSON.parse(next) : next)
            change(String(doc))
          }
          return (
            <FormField
              key={path.join(".")}
              label={
                <span translate="no">
                  {label}
                  {yaml ? " (JSON)" : ""}
                </span>
              }
            >
              {yaml ? (
                <StructuredInput value={value} write={write} />
              ) : (
                <Input
                  size="sm"
                  type={number ? "number" : "text"}
                  min={number ? 0 : undefined}
                  value={value}
                  onChange={(e) => write(e.target.value)}
                />
              )}
            </FormField>
          )
        })
      )}
      {error && (
        <p role="alert" className="text-fail-strong">
          {error.message}
        </p>
      )}
    </div>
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
