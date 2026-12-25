import { useMutation, useQuery } from "@tanstack/react-query"
import { useEffect, useRef, useState, type ReactNode } from "react"

import {
  nodeShellsQuery,
  refreshNodeShells,
  startNodeShell,
  type NodeShell,
  type NodeShells,
} from "@/api/node-shells"
import { isUnread } from "@/api/client"
import { nodesQuery } from "@/api/queries"
import { EndedBar, Session } from "@/components/dock/session"
import { NodeShellDialog } from "@/components/node-shell"
import { Problem } from "@/components/problem"
import { nodeReady } from "@/components/server-state"
import { useT } from "@/i18n"
import { closeTab, setNodeShellPod, type DockTab } from "@/lib/dock"
import { nodeShellUrl } from "@/model/node-shell"
import { Button } from "@zeabur-oss/design-system/components/button"

type NodeShellTabProps = {
  tab: Extract<DockTab, { kind: "node" }>
  shown: boolean
  focus: number
}

/** A root shell on the node: started once per ask, unless the tab's is still there. */
export function NodeShellTab({ tab, shown, focus }: NodeShellTabProps) {
  const t = useT()
  const { id, node, pod, asked } = tab
  const start = useMutation({
    mutationFn: () => startNodeShell(node, pod),
    onSuccess: (started) => {
      if ("pod" in started) setNodeShellPod(id, started.pod)
    },
    onSettled: refreshNodeShells,
  })
  // Two starts at once would make two shells, and the second would take the tab from the first.
  const open = () => {
    if (!start.isPending) start.mutate()
  }
  const answered = useRef(0)
  useEffect(() => {
    if (answered.current === asked) return
    answered.current = asked
    open()
    // oxlint-disable-next-line react-hooks/exhaustive-deps -- answers the ask, once per ask
  }, [asked])

  const review = start.data && "review" in start.data
  // The shell stays mounted under a failed or reviewed ask: unmounting it ends its session.
  return (
    <>
      {review ? (
        <NodeShellDialog
          request={{ op: "open", node }}
          onClose={() => {
            start.reset()
            if (!pod) closeTab(id)
          }}
          onApplied={(created) => {
            setNodeShellPod(id, created)
            start.reset()
          }}
        />
      ) : null}
      {start.isError ? (
        <div className={pod ? "shrink-0 p-4" : "min-h-0 flex-1 overflow-y-auto p-4"}>
          <Problem
            error={start.error}
            what={t("nodeShell.what")}
            action={
              <Button size="sm" variant="outline" onClick={open}>
                {t("common.retry")}
              </Button>
            }
          />
        </div>
      ) : null}
      {pod ? (
        <ShellInPod
          key={pod}
          node={node}
          pod={pod}
          shown={shown}
          focus={focus}
          ended={<Ended pod={pod} opening={start.isPending} onReopen={open} />}
        />
      ) : review || start.isError ? null : (
        <Starting node={node} />
      )}
    </>
  )
}

type ShellInPodProps = {
  node: string
  pod: string
  shown: boolean
  focus: number
  ended: ReactNode
}

/** The shells, and whether they were read since the caller came on screen: a list from before that
 * does not have a shell started since, or still has one that ended. */
function useShells() {
  const list = useQuery({ ...nodeShellsQuery, refetchOnMount: "always" })
  const [since] = useState(Date.now)
  return { list, read: list.dataUpdatedAt >= since }
}

/** The shell in `pod`, once it runs. Once connected the screen stays, whatever becomes of the pod. */
function ShellInPod(props: ShellInPodProps) {
  const { list, read } = useShells()
  const shell = list.data?.shells.find((s) => s.name === props.pod)
  const [entered, setEntered] = useState(false)
  const running = shell?.phase === "running"
  useEffect(() => {
    if (running) setEntered(true)
  }, [running])

  if (list.data && (entered || running)) return <Entered {...props} shells={list.data} />
  if (isUnread(list)) return <Problem error={list.error} />
  const over = shell ? shell.phase === "ended" : read
  return over ? props.ended : <Starting node={props.node} shell={shell} />
}

/** The screen under its notice. Ending the session removes the pod. */
function Entered({
  node,
  pod,
  shown,
  focus,
  ended,
  shells,
}: ShellInPodProps & { shells: NodeShells }) {
  const t = useT()
  const [attempt, setAttempt] = useState(0)
  return (
    <>
      <p className="shrink-0 border-b border-main px-4 py-2 type-meta text-pretty text-secondary">
        {t("nodeShell.notice", node, shells.deadlineSeconds / 60)}
      </p>
      <Session
        url={nodeShellUrl(window.location, pod)}
        attempt={attempt}
        project={shells.namespace}
        shown={shown}
        focus={focus}
        grant={false}
        ended={ended}
        onReconnect={() => setAttempt(attempt + 1)}
      />
    </>
  )
}

function Starting({ node, shell }: { node: string; shell?: NodeShell }) {
  const t = useT()
  const nodes = useQuery(nodesQuery)
  const server = nodes.data?.items.find(({ name }) => name === node)
  const answers = !server || nodeReady(server)
  return (
    <div className="flex min-h-0 flex-1 flex-col gap-2 overflow-y-auto p-4 text-sm">
      <output className={answers ? "text-secondary" : "text-warn-strong"}>
        {t(answers ? "nodeShell.starting" : "nodeShell.noAnswer", node)}
      </output>
      {shell?.reason && shell.reason !== "ContainerCreating" ? (
        <p className="text-warn-strong">
          <span translate="no">{shell.reason}</span>
          {shell.message ? (
            <>
              {t("common.sep")}
              <span translate="no">{shell.message}</span>
            </>
          ) : null}
        </p>
      ) : null}
    </div>
  )
}

/** The server deletes the pod when the session ends; one left behind is removed here. */
function Ended({
  pod,
  opening,
  onReopen,
}: {
  pod: string
  opening: boolean
  onReopen: () => void
}) {
  const t = useT()
  const { list, read } = useShells()
  const [removing, setRemoving] = useState(false)
  const left = list.data?.shells.some((s) => s.name === pod)
  return (
    <>
      <EndedBar
        action={
          !read ? null : left ? (
            <Button size="sm" variant="outline" onClick={() => setRemoving(true)}>
              {t("nodeShell.remove")}
            </Button>
          ) : (
            <Button size="sm" variant="outline" disabled={opening} onClick={onReopen}>
              {t("tools.reopen")}
            </Button>
          )
        }
      >
        {!read ? t("nodeShell.ended") : left ? t("nodeShell.left") : t("nodeShell.gone")}
      </EndedBar>
      {removing ? (
        <NodeShellDialog request={{ op: "remove", pod }} onClose={() => setRemoving(false)} />
      ) : null}
    </>
  )
}
