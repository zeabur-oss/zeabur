import { FormField } from "@/components/form-field"
import { useT } from "@/i18n"
import { joinContainerWords } from "@/lib/shell-words"
import { startCommand, unclosed, type StartText } from "@/model/start-command"
import { Select } from "@zeabur-oss/design-system/components/select"
import { Textarea } from "@zeabur-oss/design-system/components/textarea"

/** A shell line, or a program and its arguments. Choosing the other form converts nothing. */
export function StartFields({
  value,
  set,
  tried,
  program,
  missing,
  title,
  hint,
  example = "npm run migrate && npm start",
}: {
  value: StartText
  set: (patch: Partial<StartText>) => void
  /** Whether the person asked to go on with a field that has a problem. */
  tried: boolean
  /** The image's own start program, when known. */
  program?: readonly string[]
  /** What to say when nothing is entered, where a command is needed. */
  missing?: string
  /** The form's name for the command, where it is one field of many. */
  title?: string
  /** What the command field says of itself. */
  hint?: string
  example?: string
}) {
  const t = useT()
  const open = unclosed(value)
  const absent = missing && !startCommand(value) ? missing : undefined
  const shown = (problem?: string) => (tried && problem ? [problem] : [])
  const quote = (field: keyof typeof open) => (open[field] ? t("start.unclosed") : undefined)
  return (
    <>
      <FormField label={title ?? t("start.type")} hint={t(`start.about.${value.type}`)}>
        <Select<StartText["type"]>
          size="sm"
          value={value.type}
          onValueChange={(type) => set({ type })}
          items={(["shell", "program"] as const).map((type) => ({
            value: type,
            label: t(`start.type.${type}`),
          }))}
        />
      </FormField>
      {value.type === "shell" ? (
        <FormField label={t("tasks.command")} hint={hint} errors={shown(absent)}>
          <CommandArea
            value={value.line}
            placeholder={example}
            onChange={(line) => set({ line })}
          />
        </FormField>
      ) : (
        <>
          <FormField
            label={t("start.program")}
            hint={t("start.programHint", program?.length ? joinContainerWords(program) : undefined)}
            errors={shown(quote("program") ?? absent)}
          >
            <CommandArea value={value.program} onChange={(program) => set({ program })} />
          </FormField>
          <FormField
            label={t("start.args")}
            hint={t("start.argsHint")}
            errors={shown(quote("args"))}
          >
            <CommandArea
              value={value.args}
              placeholder="--port 8080"
              onChange={(args) => set({ args })}
            />
          </FormField>
        </>
      )}
    </>
  )
}

/** A field that keeps line breaks and grows with its text. */
function CommandArea({
  value,
  placeholder,
  onChange,
}: {
  value: string
  placeholder?: string
  onChange: (value: string) => void
}) {
  return (
    <Textarea
      size="sm"
      mono
      className="max-h-96"
      // For browsers without `field-sizing`.
      rows={Math.min(value.split("\n").length, 20)}
      value={value}
      placeholder={placeholder}
      autoComplete="off"
      autoCapitalize="none"
      onChange={(event) => onChange(event.target.value)}
    />
  )
}
