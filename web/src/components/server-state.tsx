// How a server is doing, on its card, in its row and where a terminal opens on it.
import type { Schemas } from "@/api/client"
import { StatusDot } from "@/components/status"
import { useT, type Translate } from "@/i18n"
import { cn } from "@/lib/utils"
import type { Health } from "@/model/service"

type NodeView = Schemas.NodeView

export const nodeReady = (node: NodeView) => !node.issues.some(({ kind }) => kind === "notReady")

/** The worst thing about the server in a few words. Its page lists the others. */
export function serverState(t: Translate, node: NodeView): { health: Health; words: string } {
  const [worst] = node.issues
  if (!worst) return { health: "ok", words: t("node.word.ok") }
  return { health: worst.health, words: issueWord(t, node, worst.kind) }
}

function issueWord(t: Translate, node: NodeView, kind: NodeView["issues"][number]["kind"]) {
  switch (kind) {
    case "notReady":
      return node.conditions.some((c) => c.type === "Ready" && c.status === "Unknown")
        ? t("status.unknown")
        : t("node.word.notReady")
    case "draining":
      return t("node.drainingLeft", node.movablePods ?? 0)
    case "reservedMemory":
    case "reservedCpu":
      return t("node.word.noRoom")
    default:
      return t(`node.word.${kind}`)
  }
}

export function ServerState({ node, className }: { node: NodeView; className?: string }) {
  const { health, words } = serverState(useT(), node)
  return (
    <span className={cn("flex min-w-0 items-start gap-2 type-meta text-secondary", className)}>
      <span className="flex h-lh items-center">
        <StatusDot health={health} />
      </span>
      <span className="min-w-0">{words}</span>
    </span>
  )
}
