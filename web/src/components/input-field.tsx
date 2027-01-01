// The field of an input, shared by the forms of templates and components: a switch for a boolean,
// a select for a value with choices, a picker of projects for a list of namespaces, a number
// field for an integer, a text area for another list, and a text field.
import { reading, type Schemas } from "@/api/client"
import { useQuery } from "@tanstack/react-query"
import { useId, useState, type ReactNode } from "react"
import CaretRightIcon from "~icons/ph/caret-right"

import { projectsQuery } from "@/api/queries/projects"
import { FormField, TrimmedInput } from "@/components/form-field"
import { Problem } from "@/components/problem"
import { useI18n, useT, type Translate } from "@/i18n"
import type { newSecretProblem } from "@/model/app-templates"
import {
  badItem,
  inputWords,
  isLines,
  itemsOf,
  textOf,
  textOfLines,
  type TemplateInput,
} from "@/model/inputs"
import { Checkbox } from "@zeabur-oss/design-system/components/checkbox"
import {
  Collapsible,
  CollapsibleContent,
  CollapsibleTrigger,
} from "@zeabur-oss/design-system/components/collapsible"
import { Field, FieldError } from "@zeabur-oss/design-system/components/field"
import { Label } from "@zeabur-oss/design-system/components/label"
import { Select } from "@zeabur-oss/design-system/components/select"
import { Switch } from "@zeabur-oss/design-system/components/switch"
import { Textarea } from "@zeabur-oss/design-system/components/textarea"

export type InputProblem = ReturnType<typeof newSecretProblem>

/** `value`, `fallback` and what `onChange` gives are texts of `@/model/inputs`. An input without a
 * value shows `fallback`, the value that holds then. */
export function InputField({
  focus,
  input,
  words,
  value,
  fallback = textOf(input.schema.default),
  offered,
  refused,
  problem,
  onChange,
}: {
  input: TemplateInput
  words: ReturnType<typeof inputWords>
  value: string
  fallback?: string
  offered?: string[]
  refused?: string
  problem?: InputProblem
  focus?: boolean
  onChange: (value: string) => void
}) {
  const t = useT()
  const { type, items } = input.schema
  const errors = refused ? [refused] : inputErrors(input, value || fallback, problem, t)
  if (type === "boolean")
    return (
      <SwitchField
        label={words.label}
        description={words.description}
        checked={(value || fallback) === "true"}
        errors={errors}
        onChange={(on) => onChange(String(on))}
      />
    )
  if (items?.format === "namespace")
    return (
      <NamespacesField
        label={words.label}
        description={words.description}
        names={itemsOf(value || fallback) ?? []}
        errors={errors}
        onChange={(names) => onChange(JSON.stringify(names))}
      />
    )
  if (isLines(input.schema))
    return (
      <LinesField
        label={words.label}
        description={words.description}
        value={value}
        fallback={fallback}
        errors={errors}
        onChange={onChange}
      />
    )
  return (
    <ValueField
      input={input}
      words={words}
      value={value}
      fallback={fallback}
      offered={offered}
      errors={errors}
      focus={focus}
      onChange={onChange}
    />
  )
}

/** An input with one value: a select when it has choices, else a text field. */
function ValueField({
  focus,
  input,
  words,
  value,
  fallback,
  offered,
  errors,
  onChange,
}: {
  input: TemplateInput
  words: ReturnType<typeof inputWords>
  value: string
  fallback: string
  offered?: string[]
  errors: string[]
  focus?: boolean
  onChange: (value: string) => void
}) {
  const t = useT()
  const choices =
    offered?.map((value) => ({ value, label: amountWords(value, t) })) ??
    inputChoices(input, fallback, t)
  return (
    <FormField
      label={<InputLabel label={words.label} required={input.required} />}
      hint={words.description}
      errors={errors}
    >
      {choices ? (
        <Select
          size="sm"
          className="w-full"
          value={value || fallback}
          onValueChange={onChange}
          items={choices}
        />
      ) : (
        <TrimmedInput
          size="sm"
          mono
          ref={focus ? focusSetting : undefined}
          value={value}
          type={input.secret ? "password" : "text"}
          inputMode={input.schema.type === "integer" ? "numeric" : undefined}
          placeholder={fallback}
          autoComplete="off"
          spellCheck={false}
          onValue={onChange}
        />
      )}
    </FormField>
  )
}

function focusSetting(field: HTMLInputElement | null) {
  field?.focus()
  field?.scrollIntoView({ block: "center" })
}

/** A group of inputs, under its label and description. */
export function InputGroup({
  group,
  children,
}: {
  group?: Schemas.TemplateGroup
  children: ReactNode
}) {
  const { locale } = useI18n()
  const id = useId()
  if (!group) return children
  const words = inputWords(group, locale)
  return (
    <fieldset aria-describedby={id} className="flex min-w-0 flex-col gap-5">
      <legend className="mb-1 text-sm font-medium text-main">{words.label}</legend>
      <p id={id} className="-mb-1 type-body text-secondary">
        {words.description}
      </p>
      {children}
    </fieldset>
  )
}

export function InputLabel({ label, required }: { label: string; required: boolean }) {
  const t = useT()
  return (
    <span className="flex items-center gap-2">
      <span>{label}</span>
      {required ? null : (
        <span className="font-normal text-muted-foreground">{t("add.templateOptional")}</span>
      )}
    </span>
  )
}

/** What most people leave as it is, open when it holds the field a link points to or a problem. */
export function MoreInputs({
  focus = false,
  refused,
  children,
}: {
  focus?: boolean
  refused: boolean
  children: ReactNode
}) {
  const t = useT()
  const [open, setOpen] = useState(focus)
  return (
    <Collapsible open={open || refused} onOpenChange={setOpen}>
      <CollapsibleTrigger variant="disclosure">
        <CaretRightIcon aria-hidden="true" />
        {t("add.more")}
      </CollapsibleTrigger>
      <CollapsibleContent>
        <div className="flex flex-col gap-6 pt-4">{children}</div>
      </CollapsibleContent>
    </Collapsible>
  )
}

/** The errors of a field that is no `FormField`. */
const Errors = ({ errors }: { errors: string[] }) =>
  errors.length > 0 ? (
    <Field invalid>
      <FieldError match>{errors[0]}</FieldError>
    </Field>
  ) : null

/** A switch with its label and description. */
export function SwitchField({
  label,
  description,
  checked,
  errors = [],
  disabled,
  onChange,
}: {
  label: ReactNode
  description?: string
  checked: boolean
  errors?: string[]
  /** Why it cannot change goes in the description. */
  disabled?: boolean
  onChange: (on: boolean) => void
}) {
  const id = useId()
  return (
    <div className="flex items-start gap-2.5">
      <Switch
        id={id}
        size="sm"
        checked={checked}
        disabled={disabled}
        onCheckedChange={onChange}
        className="mt-0.5"
      />
      <div className="flex min-w-0 flex-col gap-0.5">
        <Label htmlFor={id}>{label}</Label>
        {description ? (
          <p className="text-pretty type-meta text-muted-foreground">{description}</p>
        ) : null}
        <Errors errors={errors} />
      </div>
    </div>
  )
}

/** A list as a text area with one item per line. */
function LinesField({
  label,
  description,
  value,
  fallback,
  errors,
  onChange,
}: {
  label: ReactNode
  description: string
  value: string
  fallback: string
  errors: string[]
  onChange: (value: string) => void
}) {
  const t = useT()
  // The lines while the field has the focus, so that an empty line stays.
  const [typed, setTyped] = useState<string>()
  const text = value || fallback
  return (
    <FormField
      label={label}
      hint={t("common.sentences", [description, t("components.onePerLine")])}
      errors={errors}
    >
      <Textarea
        mono
        rows={3}
        value={typed ?? itemsOf(text)?.join("\n") ?? text}
        autoComplete="off"
        onChange={(event) => {
          setTyped(event.target.value)
          const next = textOfLines(event.target.value)
          onChange(next === (fallback || "[]") ? "" : next)
        }}
        onBlur={() => setTyped(undefined)}
      />
    </FormField>
  )
}

/** A checkbox for each project, and for each chosen namespace that is none. */
function NamespacesField({
  label,
  description,
  names,
  errors = [],
  onChange,
}: {
  label: ReactNode
  description?: string
  names: string[]
  errors?: string[]
  onChange: (names: string[]) => void
}) {
  const t = useT()
  const id = useId()
  const projects = reading(useQuery(projectsQuery))
  const known = projects.state === "known" ? projects.data.items.map((p) => p.name) : []
  const shown = [...known, ...names.filter((n) => !known.includes(n))]
  const toggle = (name: string, on: boolean) =>
    onChange(on ? [...names, name].sort() : names.filter((n) => n !== name))
  return (
    <fieldset className="flex min-w-0 flex-col gap-1.5">
      <legend className="mb-1 text-sm font-medium">{label}</legend>
      {description ? (
        <p className="text-pretty type-meta text-muted-foreground">{description}</p>
      ) : null}
      {projects.state === "failed" ? <Problem error={projects.error} /> : null}
      <ul className="max-h-64 divide-y divide-main overflow-y-auto rounded-lg border border-main empty:hidden">
        {shown.length === 0 && projects.state === "known" ? (
          <li className="px-3 py-2 text-muted-foreground">{t("components.noNamespaces")}</li>
        ) : null}
        {shown.map((name) => (
          <li key={name} className="flex h-10 min-w-0 items-center gap-2.5 px-3">
            <Checkbox
              id={`${id}-${name}`}
              checked={names.includes(name)}
              onCheckedChange={(on) => toggle(name, on === true)}
            />
            <Label htmlFor={`${id}-${name}`} className="min-w-0 flex-1" translate="no">
              <span className="truncate type-mono">{name}</span>
            </Label>
          </li>
        ))}
      </ul>
      <Errors errors={errors} />
    </fieldset>
  )
}

/** A duration (`14d`) or an amount of memory (`512Mi`) in words; any other value as it is. */
function amountWords(value: string, t: Translate) {
  const [, count, unit] = /^(\d+)([dwy]|[MG]i)$/.exec(value) ?? []
  if (!count || !unit) return value
  if (unit === "d" || unit === "w" || unit === "y")
    return t(`components.for.${unit}`, Number(count))
  return `${count} ${unit}B`
}

/** The select's items for an input with choices; an optional one without a default can be unset. */
function inputChoices(input: TemplateInput, fallback: string, t: Translate) {
  const choices = input.schema.enum
  if (!choices) return undefined
  const items = choices.map((choice) => ({ value: String(choice), label: String(choice) }))
  if (fallback) return items
  if (input.required) return [{ value: "", label: t("add.templateInputPick") }, ...items]
  return [{ value: "", label: t("add.templateInputUnset") }, ...items]
}

function inputErrors(input: TemplateInput, value: string, problem: InputProblem, t: Translate) {
  if (problem === "empty") return [t("add.templateInputEmpty")]
  if (problem === "taken") return [t("add.copyTaken")]
  if (problem === "invalid") return [expected(input, value, t)]
  return []
}

/** What a value must look like, for a value its schema refuses. */
function expected({ schema }: TemplateInput, value: string, t: Translate) {
  if (schema.enum) return t("add.templateInputChoice")
  switch (schema.type) {
    case "boolean":
      return t("add.templateInputBoolean")
    case "array": {
      const bad = badItem(schema, value)
      return bad === undefined ? t("add.templateInputList") : t("components.badItem", bad)
    }
    case "integer":
      return t("add.templateInputNumber", schema.minimum ?? undefined, schema.maximum ?? undefined)
    case "string":
      return expectedString(schema, value, t)
  }
}

const expectedString = (schema: TemplateInput["schema"], value: string, t: Translate) =>
  schema.maxLength != null && [...value].length > schema.maxLength
    ? t("add.templateInputLength", schema.maxLength)
    : t("add.templateInputInvalid", schema.pattern ?? "")
