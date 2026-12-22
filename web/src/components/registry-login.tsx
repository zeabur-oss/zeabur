// A private registry's login: one of the project's pull Secrets, or one typed in. A new service and
// a running one's settings ask for it the same way.
import { useQuery } from "@tanstack/react-query"
import { Input } from "@zeabur-oss/design-system/components/input"
import { Select } from "@zeabur-oss/design-system/components/select"

import { listSecretKeys } from "@/api/zeabur"
import { FormField } from "@/components/form-field"
import { useT } from "@/i18n"
import { loginComplete, newLogin, registrySecrets, type PullLogin } from "@/model/image-settings"

const NEW = "\u0000new"

/** The project's Secret names, and those that hold registry logins; empty without the right to
 * list them. */
export function useRegistrySecrets(project: string) {
  const items =
    useQuery({
      queryKey: ["project", project, "secret-keys"],
      queryFn: ({ signal }) => listSecretKeys(project, { signal }),
      retry: false,
    }).data?.items ?? []
  return { names: items.map((s) => s.name), saved: registrySecrets(items) }
}

export function RegistryLoginFields({
  value,
  onChange,
  saved,
  canCreate = true,
  server,
  disabled,
  tried,
}: {
  value: PullLogin
  onChange: (value: PullLogin) => void
  /** The Secrets to choose from. */
  saved: readonly string[]
  canCreate?: boolean
  /** The registry a new login starts with. */
  server?: string
  disabled?: boolean
  /** Whether to say what is missing. */
  tried?: boolean
}) {
  const t = useT()
  const secret = "secret" in value ? value.secret : undefined
  const names = secret === undefined || saved.includes(secret) ? saved : [secret, ...saved]
  return (
    <div className="flex min-w-0 grow flex-col gap-4">
      {names.length > 0 ? (
        <FormField label={t("registry.login")} hideLabel>
          <Select
            size="sm"
            value={secret ?? NEW}
            disabled={disabled}
            onValueChange={(name) => onChange(name === NEW ? newLogin(server) : { secret: name })}
            items={[
              ...names.map((name) => ({ value: name, label: name })),
              ...(canCreate ? [{ value: NEW, label: t("registry.new") }] : []),
            ]}
          />
        </FormField>
      ) : null}
      {"secret" in value ? null : (
        <div className="grid grid-cols-1 gap-4 sm:grid-cols-3">
          <FormField
            label={t("add.registryServer")}
            errors={tried && !loginComplete(value) ? [t("add.problem.registry")] : []}
          >
            <Input
              size="sm"
              mono
              value={value.server}
              placeholder="ghcr.io"
              autoComplete="off"
              disabled={disabled}
              onChange={(event) => onChange({ ...value, server: event.target.value })}
            />
          </FormField>
          <FormField label={t("add.registryUser")}>
            <Input
              size="sm"
              value={value.username}
              autoComplete="off"
              disabled={disabled}
              onChange={(event) => onChange({ ...value, username: event.target.value })}
            />
          </FormField>
          <FormField label={t("add.registryPassword")}>
            <Input
              size="sm"
              type="password"
              value={value.password}
              autoComplete="new-password"
              disabled={disabled}
              onChange={(event) => onChange({ ...value, password: event.target.value })}
            />
          </FormField>
        </div>
      )}
    </div>
  )
}
