// PROTOTYPE (zeabur-oss/zeabur#1567): how a template or a component is deployed. Three variants
// on /prototype/deploy, switchable with ?variant=A|B|C and ?item=wordpress|cert-manager. Mock
// data only; nothing is written.
import { useNavigate, useSearch } from "@tanstack/react-router"
import { cn } from "cn"
import { useMemo, useState } from "react"
import { stringify } from "yaml"
import CaretDownIcon from "~icons/ph/caret-down"
import CaretRightIcon from "~icons/ph/caret-right"
import MagnifyingGlassIcon from "~icons/ph/magnifying-glass"

import {
  areaLabel,
  items,
  leaves,
  optionLabel,
  pathText,
  read,
  write,
  type Area,
  type Item,
  type Obj,
  type Setting,
} from "@/routes/prototype/deploy-data"
import { PrototypeSwitcher } from "@/components/prototype-switcher"
import { Badge } from "@zeabur-oss/design-system/components/badge"
import { Button } from "@zeabur-oss/design-system/components/button"
import { Input } from "@zeabur-oss/design-system/components/input"
import { Select } from "@zeabur-oss/design-system/components/select"

const variants = [
  { key: "A", name: "預設就能部署，設定收在每個服務下" },
  { key: "B", name: "搜尋任何設定" },
  { key: "C", name: "物件和 YAML 並排" },
]

export function DeployPrototype() {
  const search = useSearch({ strict: false }) as { variant?: string; item?: string }
  const navigate = useNavigate()
  const variant = search.variant ?? "A"
  const item = items[(search.item ?? "wordpress") as keyof typeof items] ?? items.wordpress
  const state = useDeploy(item)
  const setItem = (id: string) =>
    void navigate({ to: ".", search: (s: object) => ({ ...s, item: id }), replace: true })
  return (
    <div className="relative min-h-dvh">
      {variant === "C" ? (
        <VariantC key={item.id} item={item} state={state} />
      ) : (
        <Backdrop>
          {variant === "A" ? (
            <VariantA key={item.id} item={item} state={state} />
          ) : (
            <VariantB key={item.id} item={item} state={state} />
          )}
        </Backdrop>
      )}
      <PrototypeSwitcher variants={variants} current={variant}>
        <select
          className="rounded bg-white/10 px-2 py-1 text-xs"
          value={item.id}
          onChange={(e) => setItem(e.target.value)}
        >
          <option value="wordpress">範本：WordPress</option>
          <option value="cert-manager">元件：cert-manager</option>
        </select>
      </PrototypeSwitcher>
    </div>
  )
}

type State = ReturnType<typeof useDeploy>

function useDeploy(item: Item) {
  const [byItem, setByItem] = useState<Record<string, Obj[]>>({})
  const objects = byItem[item.id] ?? item.objects
  const setObjects = (next: Obj[]) => setByItem((m) => ({ ...m, [item.id]: next }))
  const value = (s: Setting) => read(objects, s.object, s.path)
  const base = (s: Setting) => read(item.objects, s.object, s.path)
  const changed = item.settings.filter((s) => String(value(s) ?? "") !== String(base(s) ?? ""))
  const set = (s: Setting, v: string) => {
    const old = base(s)
    setObjects(write(objects, s.object, s.path, typeof old === "number" ? Number(v) : v))
  }
  const reset = (s: Setting) => setObjects(write(objects, s.object, s.path, base(s) ?? ""))
  const yaml = objects.map((o) => stringify(o)).join("---\n")
  return { objects, setObjects, value, base, changed, set, reset, yaml }
}

function Backdrop({ children }: { children: React.ReactNode }) {
  return (
    <div className="flex min-h-dvh">
      <div className="hidden flex-1 bg-black/30 p-8 text-white/60 sm:block">
        <p className="type-meta">專案 shop</p>
      </div>
      <aside className="flex h-dvh w-[min(36rem,100%)] flex-col border-l border-v2-border bg-v2-surface">
        {children}
      </aside>
    </div>
  )
}

function Header({ item, subtitle }: { item: Item; subtitle?: string }) {
  return (
    <header className="flex flex-col gap-1 border-b border-v2-border px-6 py-5">
      <div className="flex items-center gap-2">
        <h1 className="text-lg font-semibold text-main" translate="no">
          部署 {item.name}
        </h1>
        <Badge variant="secondary">{item.kind === "template" ? "範本" : "元件"}</Badge>
      </div>
      <p className="type-body text-secondary">{subtitle ?? item.tagline}</p>
    </header>
  )
}

function Footer({ state, note }: { state: State; note?: string }) {
  return (
    <footer className="flex items-center gap-3 border-t border-v2-border px-6 py-4">
      <p className="type-meta flex-1 text-muted-foreground">
        {note ??
          (state.changed.length === 0
            ? "全部用範本的預設值"
            : `調整了 ${state.changed.length} 項，其餘用預設值`)}
      </p>
      <Button>檢視計畫並部署</Button>
    </footer>
  )
}

function Inputs({ item }: { item: Item }) {
  return (
    <div className="flex flex-col gap-4">
      {item.inputs.map((input) => (
        <label key={input.name} className="flex flex-col gap-1.5">
          <span className="text-sm font-medium text-main">{input.label}</span>
          <Input defaultValue={input.value} />
          <span className="type-meta text-muted-foreground">{input.hint}</span>
        </label>
      ))}
    </div>
  )
}

const NONE = "__none"

/** One setting per row: what it is on the left, a control that fits its value on the right. */
function SettingControl({ setting, state }: { setting: Setting; state: State }) {
  const v = state.value(setting)
  const changed = state.changed.includes(setting)
  const option = setting.options?.find((o) => o.value === (v ?? ""))
  const hint = [setting.hint, option?.note].filter(Boolean).join("。")
  return (
    <div className="grid grid-cols-1 gap-x-4 gap-y-1.5 py-3 sm:grid-cols-[minmax(0,1fr)_13rem] sm:items-start">
      <div className="flex min-w-0 flex-col gap-0.5">
        <span className="text-sm text-main">
          {setting.label}
        </span>
        {hint ? <span className="type-meta text-muted-foreground">{hint}</span> : null}
      </div>
      <div className="flex flex-col items-stretch gap-1">
        <Control setting={setting} value={v} onChange={(next) => state.set(setting, next)} />
        {changed ? (
          <button
            type="button"
            className="type-meta self-end text-brand hover:underline"
            onClick={() => state.reset(setting)}
          >
            改回 {optionLabel(setting, state.base(setting))}
          </button>
        ) : null}
      </div>
    </div>
  )
}

function Control({
  setting,
  value,
  onChange,
}: {
  setting: Setting
  value: unknown
  onChange: (v: string) => void
}) {
  if (setting.options)
    return (
      <Select
        size="sm"
        className="w-full"
        value={String(value ?? "") || NONE}
        onValueChange={(next: string) => onChange(next === NONE ? "" : next)}
        items={setting.options.map((o) => ({ value: o.value || NONE, label: o.label }))}
      />
    )
  if (typeof value === "number")
    return (
      <div className="flex items-center rounded-md border border-v2-border">
        <button
          type="button"
          aria-label="少一份"
          className="px-3 py-1 text-secondary disabled:opacity-40"
          disabled={value <= 0}
          onClick={() => onChange(String(value - 1))}
        >
          −
        </button>
        <span className="flex-1 text-center text-sm text-main tabular-nums">{value}</span>
        <button
          type="button"
          aria-label="多一份"
          className="px-3 py-1 text-secondary"
          onClick={() => onChange(String(value + 1))}
        >
          +
        </button>
      </div>
    )
  const text = String(value ?? "")
  const quantity = /^(\d+(?:\.\d+)?)(Mi|Gi)$/.exec(text)
  if (quantity)
    return (
      <div className="flex gap-1.5">
        <Input
          size="sm"
          inputMode="decimal"
          className="flex-1 tabular-nums"
          value={quantity[1]}
          onChange={(e) => onChange(`${e.target.value}${quantity[2]}`)}
        />
        <Select
          size="sm"
          className="w-20"
          value={quantity[2]}
          onValueChange={(unit: string) => onChange(`${quantity[1]}${unit}`)}
          items={[
            { value: "Mi", label: "MiB" },
            { value: "Gi", label: "GiB" },
          ]}
        />
      </div>
    )
  const cpu = /^(\d+)m$/.exec(text)
  if (cpu || /^\d+(\.\d+)?$/.test(text)) {
    const cores = cpu ? Number(cpu[1]) / 1000 : Number(text)
    return (
      <div className="flex items-center gap-1.5">
        <Input
          size="sm"
          inputMode="decimal"
          className="flex-1 tabular-nums"
          value={String(cores)}
          onChange={(e) => {
            const n = Number(e.target.value)
            onChange(Number.isInteger(n) ? String(n) : `${Math.round(n * 1000)}m`)
          }}
        />
        <span className="w-20 px-2.5 text-sm text-secondary">核</span>
      </div>
    )
  }
  return <Input size="sm" value={text} onChange={(e) => onChange(e.target.value)} />
}

/** One sentence per service: what it gets, in words, with the person's changes marked. */
function serviceSummary(item: Item, service: string, state: State) {
  const of = (area: Area) => item.settings.filter((s) => s.service === service && s.area === area)
  const parts: string[] = []
  for (const s of of("storage").filter((s) => s.options)) parts.push(`磁碟 ${optionLabel(s, state.value(s))}`)
  for (const s of of("replicas")) parts.push(`${state.value(s)} 份`)
  for (const s of of("resources").filter((s) => /記憶體/.test(s.label)))
    parts.push(`記憶體上限 ${String(state.value(s)).replace(/(Mi|Gi)$/, " $1B")}`)
  for (const s of of("placement")) parts.push(optionLabel(s, state.value(s)))
  return parts.join("，")
}

// A: the first screen asks only what has no default. Each service says, in one line, what it
// will get; "調整" opens its settings in place, grouped by area. YAML is the last resort.
function VariantA({ item, state }: { item: Item; state: State }) {
  const [open, setOpen] = useState<string>()
  const [yaml, setYaml] = useState(false)
  return (
    <>
      <Header item={item} />
      <div className="flex flex-1 flex-col gap-6 overflow-y-auto px-6 py-5">
        <Inputs item={item} />
        <section className="flex flex-col gap-2">
          <h2 className="text-sm font-semibold text-main">會建立什麼</h2>
          <div className="divide-y divide-v2-border rounded-lg border border-v2-border">
            {item.services.map((svc) => {
              const settings = item.settings.filter((s) => s.service === svc.name)
              const changed = state.changed.filter((s) => s.service === svc.name).length
              const isOpen = open === svc.name
              return (
                <div key={svc.name}>
                  <button
                    type="button"
                    className="flex w-full items-start gap-3 px-4 py-3 text-left hover:bg-v2-surface-hover"
                    onClick={() => setOpen(isOpen ? undefined : svc.name)}
                  >
                    <span className="flex min-w-0 flex-1 flex-col gap-0.5">
                      <span className="flex items-center gap-2 text-sm font-medium text-main">
                        {svc.name}
                        {changed > 0 ? <Badge variant="progress">已調整 {changed}</Badge> : null}
                      </span>
                      <span className="type-meta text-secondary">{svc.what}</span>
                      <span className="type-meta text-muted-foreground">
                        {serviceSummary(item, svc.name, state)}
                      </span>
                    </span>
                    <span className="type-meta flex items-center gap-1 text-brand">
                      調整
                      {isOpen ? <CaretDownIcon /> : <CaretRightIcon />}
                    </span>
                  </button>
                  {isOpen ? (
                    <div className="flex flex-col bg-v2-surface-hover/40 px-4 pb-3">
                      <div className="divide-y divide-v2-border">
                        {(Object.keys(areaLabel) as Area[]).flatMap((area) =>
                          settings
                            .filter((s) => s.area === area)
                            .map((s) => <SettingControl key={s.id} setting={s} state={state} />),
                        )}
                      </div>
                      <p className="type-meta pt-2 text-muted-foreground">
                        找不到要改的？
                        <button
                          type="button"
                          className="text-brand hover:underline"
                          onClick={() => setYaml(true)}
                        >
                          用 YAML 改這個服務的物件
                        </button>
                      </p>
                    </div>
                  ) : null}
                </div>
              )
            })}
          </div>
        </section>
        <section className="flex flex-col gap-2">
          <button
            type="button"
            className="flex items-center gap-1 text-sm font-medium text-secondary"
            onClick={() => setYaml(!yaml)}
          >
            {yaml ? <CaretDownIcon /> : <CaretRightIcon />}
            YAML（{item.objects.length} 個物件）
          </button>
          {yaml ? <YamlBox state={state} /> : null}
        </section>
      </div>
      <Footer state={state} />
    </>
  )
}

function YamlBox({ state }: { state: State }) {
  return (
    <textarea
      className="h-96 w-full rounded-md border border-v2-border bg-v2-surface p-3 font-mono text-xs text-main"
      value={state.yaml}
      readOnly
    />
  )
}

// B: one search box over every field. The common settings are listed first by area; typing
// finds any field of any object, so nothing the template author left out is out of reach.
function VariantB({ item, state }: { item: Item; state: State }) {
  const [query, setQuery] = useState("")
  const [area, setArea] = useState<Area | "all">("all")
  const q = query.trim().toLowerCase()
  const common = item.settings.filter(
    (s) =>
      (area === "all" || s.area === area) &&
      (q === "" || `${s.label} ${s.service} ${areaLabel[s.area]}`.toLowerCase().includes(q)),
  )
  const covered = new Set(item.settings.map((s) => `${s.object}:${pathText(s.path)}`))
  const raw = useMemo(() => leaves(state.objects), [state.objects])
  const rawHits =
    q === ""
      ? []
      : raw.filter(
          (l) =>
            !covered.has(`${l.object}:${pathText(l.path)}`) &&
            `${state.objects[l.object]!.kind} ${state.objects[l.object]!.metadata.name} ${pathText(l.path)} ${String(l.value)}`
              .toLowerCase()
              .includes(q),
        )
  return (
    <>
      <Header item={item} />
      <div className="flex flex-1 flex-col gap-6 overflow-y-auto px-6 py-5">
        <Inputs item={item} />
        <section className="flex flex-col gap-3">
          <div className="flex items-baseline gap-2">
            <h2 className="flex-1 text-sm font-semibold text-main">設定</h2>
            <span className="type-meta text-muted-foreground">不改也能部署</span>
          </div>
          <div className="relative">
            <MagnifyingGlassIcon className="absolute top-1/2 left-3 size-4 -translate-y-1/2 text-muted-foreground" />
            <Input
              className="pl-9"
              value={query}
              placeholder="找設定：磁碟、記憶體、probe、image…"
              onChange={(e) => setQuery(e.target.value)}
            />
          </div>
          <div className="flex flex-wrap gap-1.5">
            {(["all", ...Object.keys(areaLabel)] as (Area | "all")[]).map((a) => (
              <button
                key={a}
                type="button"
                onClick={() => setArea(a)}
                className={cn(
                  "rounded-full border px-2.5 py-0.5 text-xs",
                  area === a ? "border-brand text-brand" : "border-v2-border text-secondary",
                )}
              >
                {a === "all" ? "全部" : areaLabel[a]}
              </button>
            ))}
          </div>
          {item.services.map((svc) => {
            const here = common.filter((s) => s.service === svc.name)
            return here.length === 0 ? null : (
              <div key={svc.name} className="flex flex-col gap-1">
                <h3 className="type-meta font-medium text-secondary">{svc.name}</h3>
                <div className="divide-y divide-v2-border rounded-lg border border-v2-border px-4">
                  {here.map((s) => (
                    <SettingControl key={s.id} setting={s} state={state} />
                  ))}
                </div>
              </div>
            )
          })}
          {common.length === 0 && rawHits.length === 0 ? (
            <p className="type-meta text-muted-foreground">沒有符合「{query}」的設定</p>
          ) : null}
          {rawHits.length > 0 ? (
            <div className="flex flex-col gap-1.5">
              <h3 className="type-meta font-medium text-secondary">
                物件裡的其他欄位（{rawHits.length}）
              </h3>
              <div className="divide-y divide-v2-border rounded-lg border border-v2-border">
                {rawHits.slice(0, 30).map((l) => {
                  const o = state.objects[l.object]!
                  return (
                    <div key={`${l.object}${pathText(l.path)}`} className="flex flex-col gap-1 px-4 py-2">
                      <span className="type-meta font-mono text-muted-foreground" translate="no">
                        {o.kind}/{o.metadata.name} {pathText(l.path)}
                      </span>
                      <Input
                        size="sm"
                        className="font-mono"
                        value={String(l.value ?? "")}
                        onChange={(e) =>
                          state.setObjects(
                            write(
                              state.objects,
                              l.object,
                              l.path,
                              typeof l.value === "number" ? Number(e.target.value) : e.target.value,
                            ),
                          )
                        }
                      />
                    </div>
                  )
                })}
              </div>
            </div>
          ) : null}
        </section>
      </div>
      <Footer state={state} />
    </>
  )
}

// C: a page, not a drawer. Left: services and their objects. Middle: the picked object's common
// settings. Right: its YAML, with the lines that differ from the template marked.
function VariantC({ item, state }: { item: Item; state: State }) {
  const [picked, setPicked] = useState(0)
  const object = state.objects[picked]!
  const settings = item.settings.filter((s) => s.object === picked)
  const before = stringify(item.objects[picked]).split("\n")
  const after = stringify(object).split("\n")
  return (
    <div className="flex min-h-dvh flex-col bg-v2-surface">
      <div className="sticky top-0 z-10 border-b border-v2-border bg-v2-surface">
        <div className="flex items-center gap-4 px-6 py-3">
          <div className="flex flex-1 flex-col">
            <span className="text-base font-semibold text-main">部署 {item.name}</span>
            <span className="type-meta text-muted-foreground">{item.tagline}</span>
          </div>
          <span className="type-meta text-muted-foreground">
            {state.changed.length === 0 ? "全部用預設值" : `調整了 ${state.changed.length} 項`}
          </span>
          <Button>檢視計畫並部署</Button>
        </div>
      </div>
      <div className="grid flex-1 grid-cols-[14rem_minmax(0,1fr)_minmax(0,1fr)] divide-x divide-v2-border">
        <nav className="flex flex-col gap-4 p-4">
          <div className="flex flex-col gap-2">
            <h2 className="type-meta font-medium text-secondary">要填的</h2>
            <Inputs item={item} />
          </div>
          {item.services.map((svc) => (
            <div key={svc.name} className="flex flex-col gap-1">
              <h2 className="type-meta font-medium text-secondary">{svc.name}</h2>
              {svc.objects.map((i) => {
                const o = state.objects[i]!
                const n = state.changed.filter((s) => s.object === i).length
                return (
                  <button
                    key={i}
                    type="button"
                    onClick={() => setPicked(i)}
                    className={cn(
                      "flex items-center gap-2 rounded-md px-2 py-1.5 text-left text-sm",
                      picked === i ? "bg-v2-surface-hover text-main" : "text-secondary",
                    )}
                  >
                    <span className="flex-1 truncate" translate="no">
                      {o.kind}/{o.metadata.name}
                    </span>
                    {n > 0 ? <Badge variant="progress">{n}</Badge> : null}
                  </button>
                )
              })}
            </div>
          ))}
        </nav>
        <section className="flex flex-col p-6">
          <h2 className="text-sm font-semibold text-main" translate="no">
            {object.kind}/{object.metadata.name}
          </h2>
          {settings.length === 0 ? (
            <p className="type-meta text-muted-foreground">這個物件沒有常用設定，直接在右邊改 YAML。</p>
          ) : (
            <div className="divide-y divide-v2-border">
              {settings.map((s) => (
                <SettingControl key={s.id} setting={s} state={state} />
              ))}
            </div>
          )}
        </section>
        <section className="flex flex-col gap-2 p-6">
          <h2 className="type-meta font-medium text-secondary">YAML，和範本不同的行標成藍色</h2>
          <pre className="overflow-x-auto rounded-md border border-v2-border p-3 font-mono text-xs leading-5">
            {after.map((line, i) => (
              <div
                key={i}
                className={cn(before.includes(line) ? "text-secondary" : "bg-brand/10 text-brand")}
              >
                {line || " "}
              </div>
            ))}
          </pre>
        </section>
      </div>
    </div>
  )
}
