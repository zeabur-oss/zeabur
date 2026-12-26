// The field of an input, shared by the forms of templates and components: a switch for a boolean,
// a select for a value with choices, a picker of projects for a list of namespaces, a number
// field for an integer, a text area for another list, and a text field.
import { reading } from "@/api/client"
import { useQuery } from "@tanstack/react-query"
import { useId, useState, type ReactNode } from "react"

import { projectsQuery } from "@/api/queries"
import { FormField, TrimmedInput } from "@/components/form-field"
import { Problem } from "@/components/problem"
import { useI18n, useT, type Locale, type Translate } from "@/i18n"
import { cn } from "@/lib/utils"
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
import { Button } from "@zeabur-oss/design-system/components/button"
import { Checkbox } from "@zeabur-oss/design-system/components/checkbox"
import {
  Field,
  FieldDescription,
  FieldError,
  FieldLabel,
} from "@zeabur-oss/design-system/components/field"
import { Input } from "@zeabur-oss/design-system/components/input"
import { Label } from "@zeabur-oss/design-system/components/label"
import { Select } from "@zeabur-oss/design-system/components/select"
import { Switch } from "@zeabur-oss/design-system/components/switch"
import { Textarea } from "@zeabur-oss/design-system/components/textarea"

export type InputProblem = ReturnType<typeof newSecretProblem>

/** `value`, `fallback` and what `onChange` gives are texts of `@/model/inputs`. An input without a
 * value shows `fallback`, the value that holds then. */
export function InputField({
  input,
  value,
  fallback = textOf(input.schema.default),
  problem,
  onChange,
}: {
  input: TemplateInput
  value: string
  fallback?: string
  problem?: InputProblem
  onChange: (value: string) => void
}) {
  const t = useT()
  const { locale } = useI18n()
  const words = inputWords(input, locale)
  const { type, items } = input.schema
  const errors = inputErrors(input, value, problem, t)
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
  const choices = inputChoices(input, fallback, t)
  return (
    <FormField
      label={
        <span className="flex items-center gap-2">
          <span>{words.label}</span>
          {input.required ? null : (
            <span className="font-normal text-muted-foreground">{t("add.templateOptional")}</span>
          )}
        </span>
      }
      hint={hintOf(words.description, fallback, locale, t)}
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
          value={value}
          inputMode={type === "integer" ? "numeric" : undefined}
          placeholder={fallback}
          autoComplete="off"
          spellCheck={false}
          onValue={onChange}
        />
      )}
    </FormField>
  )
}

/** An input as a row of a settings sheet: its words, and a control that shows the value that holds.
 * A changed one offers the default again. */
export function InputRow({
  focus,
  input,
  value,
  fallback,
  choices,
  problem,
  refused,
  onChange,
}: {
  input: TemplateInput
  value: string
  fallback: string
  /** The values to choose from, for an input that takes any value. */
  choices?: string[]
  problem?: InputProblem
  focus?: boolean
  /** Why the server refuses a value that fits the input. */
  refused?: string
  onChange: (value: string) => void
}) {
  const t = useT()
  const { locale } = useI18n()
  const words = inputWords(input, locale)
  const label = rowLabel(input, words.label)
  const errors = refused ? [refused] : inputErrors(input, value || fallback, problem, t)
  if (input.schema.items?.format === "namespace")
    return (
      <div className="px-5 py-4">
        <NamespacesField
          label={label}
          description={words.description}
          names={itemsOf(value || fallback) ?? []}
          errors={errors}
          onChange={(names) => onChange(JSON.stringify(names))}
        />
      </div>
    )
  if (isLines(input.schema))
    return (
      <div className="px-5 py-4">
        <LinesField
          label={label}
          description={words.description}
          value={value}
          fallback={fallback}
          errors={errors}
          onChange={onChange}
        />
      </div>
    )
  return (
    <Row
      label={label}
      description={words.description}
      errors={errors}
      wide={input.schema.type === "string" && !choices}
      onReset={value !== "" && value !== fallback ? () => onChange("") : undefined}
    >
      <RowControl
        focus={focus}
        input={input}
        value={value}
        fallback={fallback}
        offered={choices}
        onChange={onChange}
      />
    </Row>
  )
}

function Row({
  label,
  description,
  errors = [],
  wide,
  onReset,
  children,
}: {
  label: ReactNode
  description?: string
  /** The control is wide: on a phone it goes under the words. */
  wide?: boolean
  errors?: string[]
  onReset?: () => void
  children: ReactNode
}) {
  const t = useT()
  return (
    <Field invalid={errors.length > 0}>
      <div
        className={cn(
          "flex items-start justify-between gap-x-6 gap-y-3 px-5 py-4",
          wide && "max-sm:flex-col max-sm:items-stretch",
        )}
      >
        <div className="flex min-w-0 flex-1 flex-col gap-1">
          <FieldLabel>{label}</FieldLabel>
          {description ? <FieldDescription>{description}</FieldDescription> : null}
          <FieldError match={errors.length > 0}>{errors[0]}</FieldError>
          {onReset ? (
            <div>
              <Button variant="link" size="sm" onClick={onReset}>
                {t("components.useDefault")}
              </Button>
            </div>
          ) : null}
        </div>
        <div className="flex shrink-0 justify-end max-sm:justify-start">{children}</div>
      </div>
    </Field>
  )
}

function rowLabel(input: TemplateInput, label: string) {
  return input.label ? (
    label
  ) : (
    <span className="type-mono break-all" translate="no">
      {input.name}
    </span>
  )
}

function focusSetting(field: HTMLInputElement | null) {
  field?.focus()
  field?.scrollIntoView({ block: "center" })
}

function RowControl({
  focus,
  input,
  value,
  fallback,
  offered,
  onChange,
}: {
  input: TemplateInput
  value: string
  fallback: string
  focus?: boolean
  offered?: string[]
  onChange: (value: string) => void
}) {
  const t = useT()
  // The text while the field has the focus, so that a cleared field stays empty.
  const [typed, setTyped] = useState<string>()
  const held = value || fallback
  if (input.schema.type === "boolean")
    return (
      <Switch size="sm" checked={held === "true"} onCheckedChange={(on) => onChange(String(on))} />
    )
  const choices =
    offered?.map((value) => ({ value, label: amountWords(value, t) })) ??
    inputChoices(input, fallback, t)
  if (choices) return <Select size="sm" value={held} onValueChange={onChange} items={choices} />
  const integer = input.schema.type === "integer"
  return (
    <Input
      size="sm"
      className={integer ? "w-20" : "w-52 max-sm:w-full"}
      ref={focus ? focusSetting : undefined}
      inputMode={integer ? "numeric" : undefined}
      placeholder={t("components.notSet")}
      autoComplete="off"
      spellCheck={false}
      value={typed ?? held}
      onChange={(event) => {
        setTyped(event.target.value)
        onChange(event.target.value.trim())
      }}
      onBlur={() => setTyped(undefined)}
    />
  )
}

/** The description, then the value that holds when the field is left empty. */
function hintOf(description: string, fallback: string, locale: Locale, t: Translate) {
  if (fallback === "") return description
  const space = locale.startsWith("zh") ? "" : " "
  return `${description}${space}${t("add.templateInputDefault", fallback)}`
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
  onChange,
}: {
  label: ReactNode
  description?: string
  checked: boolean
  errors?: string[]
  onChange: (on: boolean) => void
}) {
  const id = useId()
  return (
    <div className="flex items-start gap-2.5">
      <Switch id={id} size="sm" checked={checked} onCheckedChange={onChange} className="mt-0.5" />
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
