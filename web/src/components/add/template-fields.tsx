import { useQuery } from "@tanstack/react-query"
import { useEffect, useId, useRef, useState, type ReactNode } from "react"
import CaretRightIcon from "~icons/ph/caret-right"

import * as zeabur from "@/api/zeabur"
import { clusterQuery } from "@/api/queries"
import { rules } from "@/api/rules"
import type { DeployedTemplate } from "@/api/zeabur"
import { SecretField, SecretNameField } from "@/components/add/secret-field"
import { FormField, TrimmedInput } from "@/components/form-field"
import { InputField } from "@/components/input-field"
import { useI18n, useT } from "@/i18n"
import {
  deployedValues,
  deployProblems,
  formInputs,
  groupWords,
  optionalRefused,
  startSecrets,
  startValues,
  type AppTemplate,
  type NewSecrets,
  type ProjectSecret,
  type TemplateGroup,
} from "@/model/app-templates"
import { suggestedHost } from "@/model/image-service"
import type { TemplateInput } from "@/model/inputs"
import {
  Collapsible,
  CollapsibleContent,
  CollapsibleTrigger,
} from "@zeabur-oss/design-system/components/collapsible"
import { Input } from "@zeabur-oss/design-system/components/input"

/** What the person gives: the values, the new Secrets, the domain and the name. An upgrade starts
 * from what the install was given. */
export function useTemplateInputs(
  project: string,
  template: AppTemplate,
  existing: readonly string[],
  installed?: DeployedTemplate,
) {
  const domains = useQuery(clusterQuery).data?.domains ?? {}
  const [values, setValues] = useState(() =>
    installed ? deployedValues(template, installed) : startValues(template),
  )
  const [fresh, setFresh] = useState<NewSecrets>(() => (installed ? {} : startSecrets(template)))
  const [typedHost, setHost] = useState(() => installed?.domain ?? undefined)
  const [name, setName] = useState(template.main?.name ?? "")
  const secrets = useProjectSecrets(project, template)
  const host = typedHost ?? suggestedHost(template.id, project, domains.suffixes?.[0])
  const problems = deployProblems(
    template,
    values,
    host,
    fresh,
    secrets.map((s) => s.name),
    existing,
  )
  const { form, tried, check } = useCheck(problems.refused)
  return {
    form,
    check,
    template,
    domains,
    secrets,
    values,
    setValue: (input: string, value: string) => setValues((v) => ({ ...v, [input]: value })),
    fresh,
    setFresh,
    host: host.trim(),
    setHost,
    name: name.trim(),
    setName,
    problems,
    shown: tried ? problems : undefined,
  }
}
export type TemplateInputs = ReturnType<typeof useTemplateInputs>

/** `check` says whether the form may go on. When not, each field shows what is wrong with it, and
 * the first of them has the focus. */
function useCheck(refused: boolean) {
  const form = useRef<HTMLFormElement>(null)
  const [tries, setTries] = useState(0)
  useEffect(() => {
    if (tries > 0) form.current?.querySelector<HTMLElement>("[aria-invalid=true]")?.focus()
  }, [tries])
  const check = () => {
    if (refused) setTries(tries + 1)
    return !refused
  }
  return { form, tried: tries > 0, check }
}

/** The project's Secrets by name and keys, when the template has an input that names one. The
 * list never holds a value. */
function useProjectSecrets(project: string, template: AppTemplate): readonly ProjectSecret[] {
  const query = useQuery({
    queryKey: ["project", project, "secret-keys"],
    queryFn: async ({ signal }) => await zeabur.listSecretKeys(project, { signal }),
    enabled: template.inputs.some((i) => i.namesSecret),
  })
  return query.data?.items ?? []
}

/** The install's name, the domain, and what a deploy must give. */
export function RequiredFields({
  inputs,
  upgrading,
}: {
  inputs: TemplateInputs
  upgrading?: boolean
}) {
  const { template } = inputs
  const { copyName, required } = formInputs(template)
  const wide = wideInputs(required)
  return (
    <>
      {copyName ? <TemplateField input={copyName} inputs={inputs} /> : null}
      {template.main && !upgrading ? <DisplayNameField inputs={inputs} /> : null}
      {template.needsDomain ? <DomainField inputs={inputs} upgrading={upgrading} /> : null}
      {required.length > 0 ? (
        <div className="grid gap-x-4 gap-y-5 sm:grid-cols-2">
          {required.map((input) => (
            <div key={input.name} className={wide.has(input.name) ? "sm:col-span-full" : undefined}>
              <TemplateField input={input} inputs={inputs} />
            </div>
          ))}
        </div>
      ) : null}
    </>
  )
}

/** The inputs that take a whole row: a new Secret, one without a group, and one of a group with no
 * other to stand beside. */
function wideInputs(inputs: readonly TemplateInput[]) {
  const wide = new Set<string>()
  let alone: string | undefined
  for (const { name, group, namesSecret } of inputs) {
    if (group && !namesSecret) {
      alone = alone ? undefined : name
      continue
    }
    wide.add(name)
    if (alone) wide.add(alone)
    alone = undefined
  }
  if (alone) wide.add(alone)
  return wide
}

/** What most people leave as it is, open when it holds a problem. */
export function MoreSettings({
  inputs,
  children,
}: {
  inputs: TemplateInputs
  children?: ReactNode
}) {
  const t = useT()
  const [open, setOpen] = useState(false)
  const { template, fresh, shown, values, setValue } = inputs
  const { optional } = formInputs(template)
  const named = template.inputs.filter((i) => fresh[i.name])
  if (optional.length + named.length === 0 && !children) return null
  const refused = shown !== undefined && optionalRefused(template, fresh, shown)
  return (
    <Collapsible open={open || refused} onOpenChange={setOpen}>
      <CollapsibleTrigger variant="disclosure">
        <CaretRightIcon aria-hidden="true" />
        {t("add.more")}
      </CollapsibleTrigger>
      <CollapsibleContent>
        <div className="flex flex-col gap-6 pt-4">
          {optional.map((block) => (
            <InputGroup key={block.group?.name ?? ""} group={block.group}>
              {block.inputs.map((input) => (
                <TemplateField key={input.name} input={input} inputs={inputs} />
              ))}
            </InputGroup>
          ))}
          {named.map((input) => (
            <SecretNameField
              key={input.name}
              input={input}
              value={values[input.name] ?? ""}
              problem={shown?.inputs[input.name]}
              onChange={(name) => setValue(input.name, name)}
            />
          ))}
          {children}
        </div>
      </CollapsibleContent>
    </Collapsible>
  )
}

/** A group of the template's inputs, under its label and description. */
function InputGroup({ group, children }: { group?: TemplateGroup; children: ReactNode }) {
  const { locale } = useI18n()
  const id = useId()
  if (!group) return children
  const words = groupWords(group, locale)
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

function TemplateField({ input, inputs }: { input: TemplateInput; inputs: TemplateInputs }) {
  const { template, values, setValue, fresh, setFresh, secrets, shown } = inputs
  const value = values[input.name] ?? ""
  const problem = shown?.inputs[input.name]
  if (!input.namesSecret)
    return (
      <InputField
        input={input}
        value={value}
        problem={problem}
        onChange={(next) => setValue(input.name, next)}
      />
    )
  return (
    <SecretField
      template={template}
      input={input}
      value={value}
      fresh={fresh[input.name]}
      secrets={secrets}
      problem={problem}
      emptyKeys={shown?.emptyKeys[input.name] ?? []}
      onChange={(next, keys) => {
        setValue(input.name, next)
        setFresh((now) => {
          const { [input.name]: _, ...others } = now
          return keys ? { ...others, [input.name]: keys } : others
        })
      }}
    />
  )
}

function DisplayNameField({ inputs: { template, name, setName } }: { inputs: TemplateInputs }) {
  const t = useT()
  return (
    <FormField label={t("deploy.name")}>
      <Input
        size="sm"
        defaultValue={name}
        placeholder={template.main?.name}
        maxLength={rules["TemplateChange.displayName"].maxLength}
        autoComplete="off"
        spellCheck={false}
        onChange={(event) => setName(event.target.value)}
      />
    </FormField>
  )
}

function DomainField({
  inputs: { host, setHost, domains, shown },
  upgrading,
}: {
  inputs: TemplateInputs
  upgrading?: boolean
}) {
  const t = useT()
  const ready = domains.suffixes?.some((suffix) => host.endsWith(`.${suffix}`))
  const problem = shown?.domain
  return (
    <FormField
      label={t("deploy.domain")}
      hint={upgrading ? undefined : t(ready ? "deploy.domainReady" : "deploy.domainOwn")}
      errors={problem ? [t(`add.problem.host.${problem}`)] : []}
    >
      <TrimmedInput
        size="sm"
        mono
        inputMode="url"
        value={host}
        placeholder="app.example.com"
        autoComplete="off"
        spellCheck={false}
        onValue={setHost}
      />
    </FormField>
  )
}
