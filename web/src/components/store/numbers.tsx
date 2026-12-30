// The numbers of a database or an object store: how full its disk is, and its memory and CPU.
import type { ReactNode } from "react"

import { More } from "@/components/bits"
import { useRoom } from "@/components/disks/words"
import { StatusDot } from "@/components/status"
import { useStorage } from "@/components/storage-class"
import { useT } from "@/i18n"
import { numbersOf, type NumberId } from "@/model/overview-numbers"
import { ownedDisk } from "@/model/project-disks"
import { statefulSetOf } from "@/model/recent"
import type { Pod, Service } from "@/model/service"
import type { Amount } from "@/model/usage"
import { AmountChart, useAmounts, useAmountWords } from "@/components/numbers/amounts"
import { NoticeRow, NumbersBlock, type Figure } from "@/components/numbers/numbers"
import {
  diskState,
  useFills,
  useReadyFigure,
  useSettled,
  useStorageFigure,
} from "@/components/numbers/figures"
import { useOwnedDisk } from "@/components/store/settings"

export interface Store {
  claims: string[]
  storageClass?: string | null
  storage?: string | null
  pods: Pod[]
  status: Pick<Service["status"], "health">
}

function useStoreDisk(project: string, store: Store) {
  const storage = useStorage(project)
  const fills = useFills(project, store.claims.length > 0)
  const disk = ownedDisk(storage, fills.items, store)
  return { disk, fills, state: diskState(fills, disk) }
}

export function StoreNumbers({
  project,
  store,
  desired,
  limits,
  leader,
  children,
}: {
  project: string
  store: Store
  desired: number
  /** What one replica is limited to, where that is known. */
  limits?: Amount
  /** The replica whose workload the metrics store is asked for; absent where nothing reads it. */
  leader?: string
  /** Rows above the numbers. */
  children?: ReactNode
}) {
  const t = useT()
  const { pods } = store
  const { disk, fills, state } = useStoreDisk(project, store)
  const amounts = useAmounts(project, pods)
  const words = useAmountWords()
  const storage = useStorageFigure()
  const ready = useReadyFigure()
  const range = store.status.health === "fail" ? "1h" : "24h"
  const workload = statefulSetOf(leader)
  const past = { project, workload: workload ?? { kind: "", name: "" }, range } as const
  const has = workload !== undefined && fills.state === "known"
  const slots = useSettled(
    numbersOf({
      of: "store",
      domain: false,
      requests: "none",
      check: "none",
      site: "none",
      queue: "none",
      disk: state,
      usage: amounts.state,
    }),
  )
  const amount = (id: "memory" | "cpu"): Figure => ({
    id,
    label: t(`resources.${id}`),
    ...(amounts.state === "loading" ? {} : words(id, amounts, pods, limits)),
    chart: has ? <AmountChart {...past} metric={id} /> : undefined,
  })
  const figure = (id: NumberId): Figure | undefined => {
    if (id === "storage") return storage(disk, fills)
    if (id === "ready") return ready(pods.filter((pod) => pod.ready).length, desired)
    return id === "memory" || id === "cpu" ? amount(id) : undefined
  }
  return (
    <NumbersBlock figures={slots?.map((id) => (id ? figure(id) : undefined))}>
      {children}
    </NumbersBlock>
  )
}

/** That the disk is nearly full, and what that does. */
export function DiskNotice({
  project,
  store,
  grows,
  onOpen,
}: {
  project: string
  store: Store
  grows: boolean
  onOpen: () => void
}) {
  const t = useT()
  const disk = useOwnedDisk(project, store)
  const { note } = useRoom()(disk)
  const health = disk.fill?.health
  if (health !== "warn" && health !== "fail") return null
  return (
    <NoticeRow
      dot={<StatusDot health={health} />}
      action={<More onClick={onOpen}>{t("common.view")}</More>}
    >
      {disk.unlimited && note ? note : t("volume.full", grows)}
    </NoticeRow>
  )
}
