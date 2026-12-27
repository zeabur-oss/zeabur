// The product behind a component: who installed it, its version, memory and licence.
import type { Schemas } from "@/api/client"
import { Permissions } from "@/components/component-notices"
import { DocsLink } from "@/components/docs-link"
import { Entry, Fact, Facts, Sheet } from "@/components/section"
import { useT } from "@/i18n"
import { useQuantityFormat } from "@/lib/quantity"
import { type ComponentEntry, notHere } from "@/model/component-list"
import { valueIn } from "@/model/component-settings"
import { updateOf } from "@/model/component-state"

const sources = {
  k3s: "cluster.sourceK3s",
  rke2: "cluster.sourceRke2",
  zeabur: "cluster.sourceZeabur",
  "helm-chart": "cluster.sourceHelmChart",
  helm: "cluster.sourceHelm",
  other: "cluster.sourceOther",
} as const

export function ComponentFacts({
  entry,
  plan,
  warnings,
}: {
  entry: ComponentEntry
  plan: Schemas.ComponentPlan | undefined
  warnings: Schemas.ComponentWarning[]
}) {
  const t = useT()
  const { component, installed } = entry
  const installation = installed?.installation
  return (
    <Sheet>
      <Facts>
        {installation ? <InstallationFacts installation={installation} /> : null}
        {component.memory ? (
          <Fact label={t("components.column.memory")}>
            <Memory memory={component.memory} />
          </Fact>
        ) : null}
        {plan?.releases.flatMap((r) =>
          r.generated.map((path) => {
            const address = valueIn(r.layer, path.split("."))
            if (typeof address !== "string" || !address) return null
            return (
              <Fact
                key={`${r.component}/${r.release}/${path}`}
                label={t("components.registryAddress")}
              >
                <span className="type-mono break-words" translate="no">
                  {address}
                </span>
              </Fact>
            )
          }),
        )}
        {warnings.some((w) => w.type === "privileged" && w.component === component.id) ? null : (
          <Fact label={t("components.detail.permissions")} tall>
            <Permissions component={component} />
          </Fact>
        )}
        <Fact label={t("components.detail.license")}>
          <span translate="no">{component.license}</span>
        </Fact>
        {notHere(entry) ? (
          <Fact label={t("components.detail.runsOn")}>
            <span translate="no">{t("common.list", component.distributions)}</span>
          </Fact>
        ) : null}
        {installation ? <Evidence entry={entry} /> : null}
      </Facts>
    </Sheet>
  )
}

function InstallationFacts({ installation }: { installation: Schemas.Installation }) {
  const t = useT()
  const { source, managedBy, version } = installation
  const from = source === "k3s" || source === "rke2" ? undefined : managedBy
  return (
    <>
      {version ? (
        <Fact label={t("components.detail.version")}>
          <Version installation={installation} />
        </Fact>
      ) : null}
      {source === "other" ? null : (
        <Fact label={t("components.detail.from")}>{from ?? t(sources[source])}</Fact>
      )}
    </>
  )
}

/** The installed version, and the tested one it updates to. */
function Version({ installation }: { installation: Schemas.Installation }) {
  const t = useT()
  const update = updateOf(installation)
  const note =
    installation.upgrade === "ahead"
      ? t("cluster.newerThanTested")
      : update && installation.upgrade === "behind-major"
        ? t("components.majorUpdate")
        : undefined
  return (
    <>
      <span className="type-mono" translate="no">
        {installation.version}
        {update ? ` → ${update}` : ""}
      </span>
      {note ? <span className="type-meta text-secondary">{note}</span> : null}
    </>
  )
}

/** The memory the catalog measured, with one unit of the component's heaviest work. */
function Memory({ memory }: { memory: NonNullable<Schemas.Component["memory"]> }) {
  const t = useT()
  const format = useQuantityFormat()
  const total = format.memory(memory.totalBytes)
  const idle = format.memory(memory.idle.memoryBytes)
  const key =
    memory.work?.name === "build"
      ? "components.memoryBuild"
      : memory.work?.name === "load"
        ? "components.memoryLoad"
        : "components.memoryWork"
  return <span>{memory.work ? t(key, total, idle) : t("components.memoryIdle", idle)}</span>
}

/** The objects that show this component, without the ones of its capability's other components. */
function Evidence({ entry: { component, capability } }: { entry: ComponentEntry }) {
  const t = useT()
  const prefix = `${component.displayName}: `
  const lines = capability.evidence
    .filter((line) => line.startsWith(prefix))
    .map((line) => line.slice(prefix.length))
  if (lines.length === 0) return null
  return (
    <Fact label={t("components.detail.evidence")}>
      <ul className="flex min-w-0 flex-col gap-0.5">
        {lines.map((line) => (
          <li key={line} className="type-mono break-words" translate="no">
            {line}
          </li>
        ))}
      </ul>
    </Fact>
  )
}

/** Who updates a component that Zeabur does not manage, and how to change it. */
export function ManagedElsewhere({ installation }: { installation: Schemas.Installation }) {
  const t = useT()
  const { source, packagedChart, managedBy } = installation
  const bundled = source === "k3s" || source === "rke2"
  const title = bundled
    ? t("components.bundled", t(sources[source]))
    : source === "other" && !managedBy
      ? t("components.notOurs")
      : t("components.byHelm", managedBy ?? t(sources[source]))
  return (
    <Sheet>
      <Entry
        health="idle"
        title={title}
        action={
          bundled ? (
            <DocsLink page="cluster/components" anchor={t("components.packagedAnchor")}>
              {t("components.howToChange")}
            </DocsLink>
          ) : null
        }
      >
        <p className="text-pretty text-secondary">
          {bundled
            ? t("components.bundledNext", packagedChart ?? undefined)
            : t("components.helmNext")}
        </p>
      </Entry>
    </Sheet>
  )
}
