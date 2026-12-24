// One component: what it does, how it is, and the facts of its product.
import { Link } from "@tanstack/react-router"
import type { ReactNode } from "react"
import ArrowSquareOutIcon from "~icons/ph/arrow-square-out"

import type { Schemas } from "@/api/client"
import { useOpenComponent } from "@/components/component-installs"
import { useComponentLoss, useComponentTitle } from "@/components/component-names"
import { DocsLink } from "@/components/docs-link"
import { Entry, Fact, Facts, Sheet } from "@/components/section"
import { useI18n, useT, type Translate } from "@/i18n"
import { serviceLink } from "@/lib/place"
import { useQuantityFormat } from "@/lib/quantity"
import { buttonOf } from "@/model/component-button"
import { type ComponentEntry, notHere } from "@/model/component-list"
import { updateOf } from "@/model/component-state"
import { Button, buttonVariants } from "@zeabur-oss/design-system/components/button"
import { Drawer } from "@zeabur-oss/design-system/components/drawer"

const sources = {
  k3s: "cluster.sourceK3s",
  rke2: "cluster.sourceRke2",
  zeabur: "cluster.sourceZeabur",
  "helm-chart": "cluster.sourceHelmChart",
  helm: "cluster.sourceHelm",
  other: "cluster.sourceOther",
} as const

/** The logs of the workload that is down. */
export function LogsLink({ workload }: { workload: Schemas.ObjectReference }) {
  const t = useT()
  return (
    <Link
      {...serviceLink(workload.namespace ?? "default", workload, { tab: "logs" })}
      className={buttonVariants({ variant: "outline", size: "sm" })}
    >
      {t("components.logs")}
    </Link>
  )
}

/** `parts`: the components installed with it. */
export function ComponentDetails({
  entry,
  parts,
  onClose,
}: {
  entry: ComponentEntry
  parts: string[]
  onClose: () => void
}) {
  const { t, locale } = useI18n()
  const titleOf = useComponentTitle()
  const { component, installed } = entry
  const installation = installed?.installation
  return (
    <Drawer
      open
      onOpenChange={(open) => (open ? undefined : onClose())}
      size="md"
      title={titleOf(component)}
      closeLabel={t("common.close")}
      footer={hasNext(entry) ? <Next entry={entry} onClose={onClose} /> : undefined}
    >
      <div className="flex flex-col gap-6">
        {installed?.word === "down" ? <Down id={component.id} down={installed.down} /> : null}
        <p className="type-body text-pretty text-main">
          {component.summary[locale] ?? component.summary.en}
        </p>
        <Sheet>
          <Facts>
            <Fact label={t("components.column.component")}>
              <span translate="no">{component.displayName}</span>
            </Fact>
            {installation?.version ? (
              <Fact label={t("components.detail.version")}>
                <Version installation={installation} />
              </Fact>
            ) : null}
            {installation && installation.source !== "other" ? (
              <Fact label={t("components.detail.from")}>
                {installation.source === "k3s" || installation.source === "rke2"
                  ? t(sources[installation.source])
                  : (installation.managedBy ?? t(sources[installation.source]))}
              </Fact>
            ) : null}
            {component.memory ? (
              <Fact label={t("components.column.memory")}>
                <Memory memory={component.memory} />
              </Fact>
            ) : null}
            {parts.length > 0 ? (
              <Fact label={t("components.detail.also")}>
                <span translate="no">{t("common.list", parts)}</span>
              </Fact>
            ) : null}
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
        <Notes component={component} installation={installation} />
        <a
          href={component.homepage}
          target="_blank"
          rel="noreferrer noopener"
          className="inline-flex items-center gap-1 self-start type-meta text-secondary hover:text-main"
        >
          {t("components.detail.homepage")}
          <ArrowSquareOutIcon className="size-3" aria-hidden="true" />
          <span className="sr-only">{t("settings.opensInNewTab")}</span>
        </a>
      </div>
    </Drawer>
  )
}

function Down({ id, down }: { id: string; down: Schemas.ObjectReference | undefined }) {
  const t = useT()
  const loss = useComponentLoss()(id)
  return (
    <Sheet>
      <Entry
        health="fail"
        title={t("components.word.down")}
        action={down ? <LogsLink workload={down} /> : null}
      >
        {loss ? <p className="text-pretty text-secondary">{loss}</p> : null}
      </Entry>
    </Sheet>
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

function notesOf(
  t: Translate,
  component: Schemas.Component,
  installation: Schemas.Installation | undefined,
): { key: string; text: string; link?: ReactNode }[] {
  if (!installation)
    return component.unsupported
      ? [{ key: "unsupported", text: t(`components.unsupported.${component.unsupported}`) }]
      : []
  const { unstarted, outdated, packagedChart, source } = installation
  return [
    ...(unstarted?.length
      ? [{ key: "unstarted", text: t("components.unstarted", t("common.list", unstarted)) }]
      : outdated
        ? [{ key: "outdated", text: t("components.outdatedNote") }]
        : []),
    // K3s and RKE2 change a packaged chart's values through a HelmChartConfig.
    ...(packagedChart
      ? [
          {
            key: "packaged",
            text: t("components.packaged", t(sources[source]), packagedChart),
            link: (
              <DocsLink page="cluster/components" anchor={t("components.packagedAnchor")}>
                {t("components.packagedHow")}
              </DocsLink>
            ),
          },
        ]
      : []),
    // Zeabur writes the HelmChart again, so an edit of it does not stay.
    ...(source === "zeabur"
      ? [
          {
            key: "values",
            text: t("components.valuesWhere"),
            link: (
              <DocsLink page="cluster/components" anchor={t("components.valuesAnchor")}>
                {t("components.valuesHow")}
              </DocsLink>
            ),
          },
        ]
      : []),
  ]
}

function Notes(props: {
  component: Schemas.Component
  installation: Schemas.Installation | undefined
}) {
  const t = useT()
  const notes = notesOf(t, props.component, props.installation)
  if (notes.length === 0) return null
  return (
    <ul className="flex flex-col gap-3">
      {notes.map((note) => (
        <li key={note.key} className="flex flex-col gap-1 type-body text-pretty text-secondary">
          {note.text}
          {note.link}
        </li>
      ))}
    </ul>
  )
}

/** Zeabur can install, change or remove it: not one that K3s, RKE2 or Helm manages. */
const hasNext = (entry: ComponentEntry) =>
  !notHere(entry) && buttonOf(entry.installed?.installation) !== undefined

/** The button that opens the component's plan. */
function Next({ entry, onClose }: { entry: ComponentEntry; onClose: () => void }) {
  const t = useT()
  const install = useOpenComponent()
  const { component, installed } = entry
  const installation = installed?.installation
  const update = installation ? updateOf(installation) : undefined
  const label = () => {
    switch (installed?.word) {
      case undefined:
        return t(component.unsupported ? "components.howToInstall" : "settings.installCommand")
      case "installFailed":
      case "removeFailed":
        return t("components.why")
      case "incomplete":
        return t("components.continue")
      case "changed":
        return t("components.applyChanges")
      case "update":
        return update ? t("components.updateTo", update) : t("components.update")
      default:
        return t("components.manage")
    }
  }
  return (
    <Button
      size="sm"
      variant={
        installed?.word === "running" || installed?.word === "installed" ? "outline" : "default"
      }
      onClick={() => {
        onClose()
        install(component.id)
      }}
    >
      {label()}
    </Button>
  )
}
