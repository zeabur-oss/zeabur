import type { ReactNode } from "react"
import BracketsCurlyIcon from "~icons/ph/brackets-curly"
import DotsThreeIcon from "~icons/ph/dots-three"
import PencilSimpleIcon from "~icons/ph/pencil-simple"
import ProhibitIcon from "~icons/ph/prohibit"

import type { Schemas } from "@/api/client"
import { CopyButton } from "@/components/bits"
import { EmptyPage, NothingFound } from "@/components/empty-page"
import { GatedMenuItem } from "@/components/gate"
import type { usePlanner } from "@/components/plan/planner"
import { useT } from "@/i18n"
import { kindName } from "@/i18n/kind-name"
import type { EnvRow } from "@/model/env-edit"
import { filterGroup, type ObjectGroup } from "@/model/env-groups"
import { importedKeys, overriddenBy, type ImportedKey } from "@/model/imported-keys"
import { useVariables } from "@/routes/service/variable-context"
import { GivenRow, Line, Name, Value, VariableRow } from "@/routes/service/variable-row"
import { Masked, PendingMark, SecretToggle, sourceWords } from "@/routes/service/variable-sources"
import { Button } from "@zeabur-oss/design-system/components/button"
import { Container } from "@zeabur-oss/design-system/components/container"
import { Menu, MenuContent, MenuTrigger } from "@zeabur-oss/design-system/components/menu"

export function Group({
  id,
  title,
  action,
  children,
}: {
  id?: string
  title: ReactNode
  action?: ReactNode
  children: ReactNode
}) {
  return (
    <Container
      id={id}
      variant="list"
      className="scroll-mt-4"
      title={<h3 className="min-w-0 truncate">{title}</h3>}
      titleAction={action}
    >
      {children}
    </Container>
  )
}

const Rows = ({ children }: { children: ReactNode }) => (
  <ul className="flex flex-col divide-y divide-main">{children}</ul>
)

/** Rows under the name of each container, when the service has several. */
function ByContainer<T extends { container: string }>({
  items,
  children,
}: {
  items: readonly T[]
  children: (item: T) => ReactNode
}) {
  const { service, multi } = useVariables()
  if (!multi) return <Rows>{items.map(children)}</Rows>
  return service.containers.map(({ name }) => {
    const mine = items.filter((item) => item.container === name)
    if (mine.length === 0) return null
    return (
      <section key={name} aria-label={name}>
        <h4 className="px-4 pt-3 type-mono text-xs text-tertiary" translate="no">
          {name}
        </h4>
        <Rows>{mine.map(children)}</Rows>
      </section>
    )
  })
}

/** The variables set on the service itself; one just added is first. */
export function OwnGroup({ rows }: { rows: EnvRow[] }) {
  const t = useT()
  const { editor, matches, query, clearQuery } = useVariables()
  const shown = rows.filter((row) => row.id === editor.openId || matches(row.name, row.value))
  const added = shown.filter((row) => !row.was)
  const stored = shown.filter((row) => row.was)
  return (
    <Group title={t("vars.envGroup")}>
      {added.length > 0 ? (
        <Rows>
          {added.map((row) => (
            <VariableRow key={row.id} row={row} />
          ))}
        </Rows>
      ) : null}
      {stored.length > 0 ? (
        <ByContainer items={stored}>{(row) => <VariableRow key={row.id} row={row} />}</ByContainer>
      ) : null}
      {shown.length === 0 ? (
        rows.length === 0 ? (
          <NoVariables />
        ) : (
          <NothingFound title={t("vars.noMatch")} query={query} onClear={clearQuery} framed />
        )
      ) : null}
    </Group>
  )
}

function NoVariables() {
  const t = useT()
  const { editor, editable, change } = useVariables()
  const mayAdd = editable && change.open
  return (
    <EmptyPage
      icon={BracketsCurlyIcon}
      title={t("vars.none")}
      text={mayAdd ? t("vars.noneHint") : undefined}
      framed
    >
      {mayAdd ? (
        <Button variant="outline" size="sm" onClick={() => editor.view("add")}>
          {t("vars.add")}
        </Button>
      ) : null}
    </EmptyPage>
  )
}

/** The variables an import gives; undefined while its keys are not read. */
function useImportedKeys() {
  const { configMaps, secrets } = useVariables()
  return (imported: Schemas.ImportedEnv) => {
    const { kind, name = "" } = imported.source
    return importedKeys(
      imported,
      kind === "ConfigMap" ? configMaps.get(name ?? "") : undefined,
      kind === "Secret" ? secrets.states[name ?? ""]?.values : undefined,
    )
  }
}

/** The variables read from one ConfigMap or Secret. */
export function ObjectFrame({
  group,
  planner,
}: {
  group: ObjectGroup
  planner: ReturnType<typeof usePlanner>
}) {
  const t = useT()
  const { editor, secrets, readSecrets, openObject, matches, valueOf } = useVariables()
  const { kind, name } = group
  const { items, imports } = filterGroup(group, {
    matches,
    keysOf: useImportedKeys(),
    valueOf,
    openId: editor.openId,
  })
  if (items.length + imports.length === 0) return null
  const secret = kind === "Secret"
  const edit = t(secret ? "vars.editSecret" : "vars.editConfig")
  return (
    <Group
      id={`vars-${kind.toLowerCase()}-${name}`}
      title={
        <>
          {kindName(t, kind)} <span translate="no">{name}</span>
        </>
      }
      action={
        <span className="-my-1 flex items-center gap-1">
          {secret ? (
            <SecretToggle
              name={name}
              state={secrets.states[name]}
              locked={secrets.locked}
              gate={readSecrets}
              onReveal={() => secrets.show(name)}
              onHide={() => secrets.hide(name)}
            />
          ) : null}
          <Button
            variant="ghost"
            size="xs"
            aria-label={`${edit} ${name}`}
            onClick={() => openObject({ kind, name })}
          >
            <PencilSimpleIcon aria-hidden="true" data-icon="inline-start" />
            <span className="max-sm:sr-only">{edit}</span>
          </Button>
          <StopMenu group={group} planner={planner} />
        </span>
      }
    >
      {items.length > 0 ? (
        <ByContainer items={items}>
          {(item) =>
            "env" in item ? (
              <GivenRow key={`${item.container}/${item.env.name}`} {...item} />
            ) : (
              <VariableRow key={item.id} row={item} />
            )
          }
        </ByContainer>
      ) : null}
      {imports.length > 0 ? (
        <ByContainer items={imports}>
          {(item) => (
            <ImportedRows key={`${item.container}/${item.imported.origin.fieldPath}`} {...item} />
          )}
        </ByContainer>
      ) : null}
    </Group>
  )
}

/** Stops reading a ConfigMap or Secret that a container reads whole; the object stays. */
function StopMenu({
  group,
  planner,
}: {
  group: ObjectGroup
  planner: ReturnType<typeof usePlanner>
}) {
  const t = useT()
  const { service, multi, editable, change } = useVariables()
  const { kind, name } = group
  const containers = [
    ...new Set(group.imports.filter((i) => !i.imported.readOnly).map((i) => i.container)),
  ]
  if (!editable || containers.length === 0) return null
  const workload = { kind: service.kind, name: service.name }
  const stop = (container: string) =>
    planner.plan({
      title: t("useShared.stop", name),
      service: workload,
      changes: [
        {
          op: "envImport",
          workload,
          container: multi ? container : undefined,
          kind,
          name,
          remove: true,
        },
      ],
    })
  return (
    <Menu>
      <MenuTrigger
        render={
          <Button variant="muted" size="icon-xs" aria-label={t("connect.actionsFor", name)} />
        }
      >
        <DotsThreeIcon aria-hidden="true" />
      </MenuTrigger>
      <MenuContent align="end">
        {containers.map((container) => (
          <GatedMenuItem key={container} gate={change} onClick={() => stop(container)}>
            <ProhibitIcon aria-hidden="true" />
            {t("useShared.stop", name)}
            {multi ? <span className="text-tertiary">{container}</span> : null}
          </GatedMenuItem>
        ))}
      </MenuContent>
    </Menu>
  )
}

/** Why a variable an import gives is not used, when another source sets that name. */
function useUnused(container: string, imported: Schemas.ImportedEnv) {
  const t = useT()
  const { service } = useVariables()
  const keysOf = useImportedKeys()
  const own = service.containers.find((c) => c.name === container)
  const all = own?.importedEnv ?? []
  const names = new Set((own?.env ?? []).map((env) => env.name))
  const imports = all.map((other) => ({
    source: sourceWords(t, other.source, true),
    names: keysOf(other)?.map((k) => k.name),
  }))
  return (variable: string) => {
    const by = overriddenBy(variable, all.indexOf(imported), names, imports)
    if (!by) return undefined
    return "env" in by ? t("vars.overriddenByEnv") : t("vars.overriddenBy", by.source)
  }
}

/** The variables one `envFrom` import gives. */
function ImportedRows({
  container,
  imported,
}: {
  container: string
  imported: Schemas.ImportedEnv
}) {
  const t = useT()
  const { matches } = useVariables()
  const unused = useUnused(container, imported)
  const keys = useImportedKeys()(imported)
  const pending = imported.pendingRestart ? <PendingMark pending={imported.pendingRestart} /> : null
  if (!keys)
    return (
      <Line
        name={
          <span className="type-body">
            {imported.keyCount == null ? t("vars.keysUnknown") : t("vars.keys", imported.keyCount)}
          </span>
        }
        value={null}
        actions={pending}
      />
    )
  return keys
    .filter((entry) => matches(entry.name, entry.value, imported.prefix, imported.source.name))
    .map((entry) => (
      <ImportedRow key={entry.key} entry={entry} unused={unused(entry.name)} pending={pending} />
    ))
}

function ImportedRow({
  entry,
  unused,
  pending,
}: {
  entry: ImportedKey
  unused?: string
  pending: ReactNode
}) {
  const t = useT()
  const { value, binary } = entry
  return (
    <Line
      name={<Name struck={unused !== undefined}>{entry.name}</Name>}
      value={
        <>
          {value !== undefined ? <Value>{value}</Value> : binary ? null : <Masked />}
          {binary ? <span className="text-xs text-tertiary">{t("data.binary")}</span> : null}
          {unused ? <span className="text-xs text-tertiary">{unused}</span> : null}
        </>
      }
      actions={
        <>
          {pending}
          {value ? <CopyButton value={value} of={entry.name} /> : null}
        </>
      }
    />
  )
}

/** The variables Kubernetes fills in for each replica. */
export function SystemGroup({ items }: { items: { container: string; env: Schemas.EnvVar }[] }) {
  const t = useT()
  const { matches } = useVariables()
  const shown = items.filter(({ env }) => matches(env.name))
  if (shown.length === 0) return null
  return (
    <Group id="vars-system" title={t("vars.fromCluster")}>
      <ByContainer items={shown}>
        {(item) => <GivenRow key={`${item.container}/${item.env.name}`} {...item} />}
      </ByContainer>
    </Group>
  )
}
