import { Link } from "@tanstack/react-router"
import type { ReactNode } from "react"
import BracketsCurlyIcon from "~icons/ph/brackets-curly"
import FolderIcon from "~icons/ph/folder"
import TerminalWindowIcon from "~icons/ph/terminal-window"
import TextAlignLeftIcon from "~icons/ph/text-align-left"

import { useLogsReadable } from "@/api/logs-access"
import { GateTip, useGate } from "@/components/gate"
import { Explain, FoldedRows, Section } from "@/components/section"
import { plainReason, StatusDot, useStatusFacts } from "@/components/status"
import { useI18n, useT } from "@/i18n"
import { openShell } from "@/lib/dock"
import { formatAgo } from "@/lib/format"
import { podLogsLink, podObjectLink } from "@/lib/place"
import {
  healthRank,
  isTask,
  podFacts,
  replicaCounts,
  shortPodName,
  type Pod,
  type Service,
} from "@/model/service"
import { Button, buttonVariants } from "@zeabur-oss/design-system/components/button"

const SHOWN = 5

/** A service's replicas, the ones in trouble first, each with its logs, terminal and files. */
export function Replicas({
  project,
  service,
  onFiles,
  action,
  children,
}: {
  project: string
  service: Service
  onFiles: (pod: string) => void
  action?: ReactNode
  /** Under the rows, such as what Zeabur cannot tell about them. */
  children?: ReactNode
}) {
  const t = useT()
  const { ready, desired } = replicaCounts(service)
  const pods = service.pods.toSorted((a, b) => healthRank[a.health] - healthRank[b.health])
  return (
    <Section
      id="replicas"
      title={<Explain means={t("explain.replicas")}>{t("pod.pods")}</Explain>}
      count={isTask(service.kind) ? undefined : t("attention.ready", ready, desired)}
      action={action}
    >
      {pods.length === 0 ? (
        <p className="px-5 py-3.5 type-body text-secondary">{t("pod.none")}</p>
      ) : (
        <FoldedRows items={pods} limit={SHOWN} keyOf={(pod) => pod.name}>
          {(pod) => (
            <ReplicaRow
              project={project}
              service={service}
              pod={pod}
              onFiles={() => onFiles(pod.name)}
            />
          )}
        </FoldedRows>
      )}
      {children}
    </Section>
  )
}

function ReplicaRow({
  project,
  service,
  pod,
  onFiles,
}: {
  project: string
  service: Service
  pod: Pod
  onFiles: () => void
}) {
  const t = useT()
  const { locale } = useI18n()
  const facts = useStatusFacts()(undefined, pod.restarts > 0 ? podFacts(pod) : undefined)
  const word = plainReason(t, pod.cause) ?? t(pod.ready ? "pod.ready" : "pod.notReady")
  return (
    <div className="flex min-h-14 min-w-0 items-center gap-x-3 gap-y-1 px-5 py-2.5">
      <StatusDot health={pod.health} />
      <div className="flex min-w-0 flex-1 flex-col gap-0.5">
        <span className="truncate font-mono text-sm font-medium" translate="no" title={pod.name}>
          {shortPodName(service, pod)}
        </span>
        <span className="flex flex-wrap gap-x-3 type-meta text-secondary">
          <span className={pod.health === "ok" ? "sr-only" : "text-main"}>{word}</span>
          {pod.node ? <span translate="no">{pod.node}</span> : null}
          {pod.createdAt ? (
            <span>{t("overview.started", formatAgo(pod.createdAt, locale))}</span>
          ) : null}
          {facts ? <span>{facts}</span> : null}
        </span>
      </div>
      <ReplicaActions project={project} service={service} pod={pod} onFiles={onFiles} />
    </div>
  )
}

/** The replica's logs, terminal, files and YAML; icons alone on a phone. */
function ReplicaActions({
  project,
  service,
  pod,
  onFiles,
}: {
  project: string
  service: Service
  pod: Pod
  onFiles: () => void
}) {
  const t = useT()
  const logs = useLogsReadable(project)
  const terminal = useGate(project, "openTerminal")
  const button = buttonVariants({ variant: "ghost", size: "xs" })
  return (
    <span className="-mr-2 flex shrink-0 items-center">
      {logs ? (
        <Link
          {...podLogsLink(project, service, pod.name)}
          className={button}
          aria-label={t("pod.logsOf", pod.name)}
        >
          <TextAlignLeftIcon aria-hidden="true" />
          <span className="max-sm:hidden">{t("tab.logs")}</span>
        </Link>
      ) : null}
      {isTask(service.kind) ? null : (
        <GateTip gate={terminal}>
          <Button
            variant="ghost"
            size="xs"
            aria-label={t("pod.terminalOf", pod.name)}
            onClick={() => openShell(project, service, pod.name)}
          >
            <TerminalWindowIcon aria-hidden="true" />
            <span className="max-sm:hidden">{t("tab.terminal")}</span>
          </Button>
        </GateTip>
      )}
      <Button variant="ghost" size="xs" aria-label={t("pod.filesOf", pod.name)} onClick={onFiles}>
        <FolderIcon aria-hidden="true" />
        <span className="max-sm:hidden">{t("tab.files")}</span>
      </Button>
      <Link
        {...podObjectLink(project, pod.name)}
        className={button}
        aria-label={t("yaml.label", pod.name)}
      >
        <BracketsCurlyIcon aria-hidden="true" />
        <span className="max-sm:hidden">{t("pod.yaml")}</span>
      </Link>
    </span>
  )
}
