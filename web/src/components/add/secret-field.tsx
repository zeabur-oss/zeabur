import { FormField, TrimmedInput } from "@/components/form-field"
import type { InputProblem } from "@/components/input-field"
import { useI18n, useT, type Translate } from "@/i18n"
import {
  emptySecret,
  heldSecrets,
  suggestedSecretName,
  type AppTemplate,
  type ProjectSecret,
} from "@/model/app-templates"
import { inputWords, type TemplateInput } from "@/model/inputs"
import { Input } from "@zeabur-oss/design-system/components/input"
import { Select } from "@zeabur-oss/design-system/components/select"

const NEW = "\u0000new"

/** A sign-in reads as an account and its password. Other keys keep the name the template uses. */
const SIGN_IN = [
  ["username", "db.username"],
  ["password", "db.password"],
] as const
const signIn = (key: string) => SIGN_IN.findIndex(([name]) => name === key)
const accountFirst = (keys: readonly string[]) => keys.toSorted((a, b) => signIn(a) - signIn(b))

function secretChoices(
  input: TemplateInput,
  secrets: readonly ProjectSecret[],
  value: string,
  fresh: boolean,
  t: Translate,
) {
  const keys = input.secretKeys ?? []
  const held = heldSecrets(input, secrets)
  const offered = value && !fresh && !held.includes(value) ? [value, ...held] : held
  const keysOf = (name: string) => secrets.find((s) => s.name === name)?.keys ?? keys
  return [
    ...(input.required ? [] : [{ value: "", label: t("add.templateInputUnset") }]),
    ...offered.map((name) => ({ value: name, label: `${name} (${keysOf(name).join(", ")})` })),
    ...(keys.length > 0 ? [{ value: NEW, label: t("vars.moveNew") }] : []),
  ]
}

function secretNameErrors(problem: InputProblem, t: Translate) {
  if (problem === "empty") return [t("add.templateInputEmpty")]
  if (problem === "invalid") return [t("vars.badSecretName")]
  if (problem === "taken") return [t("vars.secretExists")]
  return []
}

interface SecretProps {
  template: AppTemplate
  input: TemplateInput
  value: string
  /** The new Secret's values by key, when the person makes one. */
  fresh?: Record<string, string>
  secrets: readonly ProjectSecret[]
  problem?: InputProblem
  onChange: (value: string, fresh?: Record<string, string>) => void
}

/** An input that names a Secret: the values of a new one, or a Secret of the project that holds
 * its keys. */
export function SecretField({
  emptyKeys,
  ...props
}: SecretProps & { emptyKeys: readonly string[] }) {
  const { input, value, fresh, onChange } = props
  return (
    <fieldset className="flex min-w-0 flex-col gap-3">
      <SecretChoice {...props} />
      {fresh ? (
        <div className="grid gap-x-4 gap-y-5 sm:grid-cols-2">
          {accountFirst(input.secretKeys ?? []).map((key) => (
            <SecretKeyField
              key={key}
              name={key}
              value={fresh[key] ?? ""}
              empty={emptyKeys.includes(key)}
              onChange={(next) => onChange(value, { ...fresh, [key]: next })}
            />
          ))}
        </div>
      ) : null}
    </fieldset>
  )
}

/** A new Secret, or one of the project's. Without one to pick, only what it is for. */
function SecretChoice({ template, input, value, fresh, secrets, problem, onChange }: SecretProps) {
  const t = useT()
  const { locale } = useI18n()
  const words = inputWords(input, locale)
  const items = secretChoices(input, secrets, value, !!fresh, t)
  if (fresh && items.length === 1)
    return (
      <legend className="mb-3 flex flex-col gap-1">
        <span className="type-body font-medium text-main">{words.label}</span>
        <span className="type-body text-secondary">{t("deploy.secretHint")}</span>
      </legend>
    )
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
      hint={t("add.templateSecretHint")}
      errors={fresh ? [] : secretNameErrors(problem, t)}
    >
      <Select
        size="sm"
        className="w-full"
        value={fresh ? NEW : value}
        onValueChange={(choice) =>
          choice === NEW
            ? onChange(suggestedSecretName(template, input), emptySecret(input))
            : onChange(choice)
        }
        items={items}
      />
    </FormField>
  )
}

function SecretKeyField({
  name,
  value,
  empty,
  onChange,
}: {
  name: string
  value: string
  empty: boolean
  onChange: (value: string) => void
}) {
  const t = useT()
  const known = SIGN_IN.find(([key]) => key === name)
  return (
    <FormField
      className="last:odd:col-span-full"
      label={
        known ? (
          t(known[1])
        ) : (
          <span className="font-mono" translate="no">
            {name}
          </span>
        )
      }
      errors={empty ? [t("add.templateInputEmpty")] : []}
    >
      <Input
        size="sm"
        type={name === "username" ? "text" : "password"}
        autoComplete={name === "username" ? "off" : "new-password"}
        value={value}
        onChange={(event) => onChange(event.target.value)}
      />
    </FormField>
  )
}

/** What a new Secret is called in the project. */
export function SecretNameField({
  input,
  value,
  problem,
  onChange,
}: {
  input: TemplateInput
  value: string
  problem?: InputProblem
  onChange: (name: string) => void
}) {
  const t = useT()
  const { locale } = useI18n()
  return (
    <FormField
      label={t("deploy.secretName", inputWords(input, locale).label)}
      errors={secretNameErrors(problem, t)}
    >
      <TrimmedInput
        size="sm"
        mono
        value={value}
        autoComplete="off"
        spellCheck={false}
        onValue={onChange}
      />
    </FormField>
  )
}
