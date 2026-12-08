// PROTOTYPE (zeabur-oss/zeabur#1567): how a template or a component is deployed. Three variants
// on /prototype/deploy, switchable with ?variant=A|B|C and ?item=wordpress|cert-manager. Mock
// data only; nothing is written.
import { useNavigate, useSearch } from "@tanstack/react-router"
import { cn } from "cn"
import { useMemo, useState } from "react"
import { parseAllDocuments, stringify } from "yaml"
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
      <h1 className="text-lg font-semibold text-main" translate="no">
        部署 {item.name}
      </h1>
      <p className="type-body text-secondary">{subtitle ?? item.tagline}</p>
    </header>
  )
}

function Footer() {
  return (
    <footer className="flex justify-end border-t border-v2-border px-6 py-4">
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
          {input.hint ? <span className="type-meta text-muted-foreground">{input.hint}</span> : null}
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
          aria-label="減少"
          className="px-3 py-1 text-secondary disabled:opacity-40"
          disabled={value <= 0}
          onClick={() => onChange(String(value - 1))}
        >
          −
        </button>
        <span className="flex-1 text-center text-sm text-main tabular-nums">
          {value}
          {setting.unit ? ` ${setting.unit}` : ""}
        </span>
        <button
          type="button"
          aria-label="增加"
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

// A: the first screen asks only what has no default. "調整" opens one service: its settings one
// row each, a search over every field of its objects, and its YAML.
function VariantA({ item, state }: { item: Item; state: State }) {
  const [open, setOpen] = useState<string>()
  return (
    <>
      <Header item={item} />
      <div className="flex flex-1 flex-col gap-6 overflow-y-auto px-6 py-5">
        <Inputs item={item} />
        <section className="flex flex-col gap-2">
          <h2 className="text-sm font-semibold text-main">會建立什麼</h2>
          <div className="divide-y divide-v2-border rounded-lg border border-v2-border">
            {item.services.map((svc) => {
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
                    </span>
                    <span className="type-meta flex items-center gap-1 text-brand">
                      調整
                      {isOpen ? <CaretDownIcon /> : <CaretRightIcon />}
                    </span>
                  </button>
                  {isOpen ? <ServicePanel item={item} service={svc} state={state} /> : null}
                </div>
              )
            })}
          </div>
        </section>
      </div>
      <Footer />
    </>
  )
}

const SHORT_LIST = 5

function ServicePanel({
  item,
  service,
  state,
}: {
  item: Item
  service: Item["services"][number]
  state: State
}) {
  const [tab, setTab] = useState<"settings" | "yaml">("settings")
  const [query, setQuery] = useState("")
  const [all, setAll] = useState(false)
  const q = query.trim().toLowerCase()
  const ordered = (Object.keys(areaLabel) as Area[]).flatMap((area) =>
    item.settings.filter((s) => s.service === service.name && s.area === area),
  )
  const matched = ordered.filter((s) => q === "" || `${s.label} ${s.hint ?? ""} ${pathText(s.path)}`.toLowerCase().includes(q))
  const long = q === "" && !all && matched.length > SHORT_LIST + 1
  const shown = long ? matched.slice(0, SHORT_LIST) : matched
  const covered = new Set(item.settings.map((s) => `${s.object}:${pathText(s.path)}`))
  const rawHits =
    q === ""
      ? []
      : leaves(state.objects).filter(
          (l) =>
            service.objects.includes(l.object) &&
            !covered.has(`${l.object}:${pathText(l.path)}`) &&
            `${pathText(l.path)} ${String(l.value)}`.toLowerCase().includes(q),
        )
  return (
    <div className="flex flex-col gap-3 bg-v2-surface-hover/40 px-4 pt-1 pb-4">
      <div className="flex items-center gap-2">
        <div className="flex rounded-md border border-v2-border p-0.5 text-xs">
          {(["settings", "yaml"] as const).map((t) => (
            <button
              key={t}
              type="button"
              onClick={() => setTab(t)}
              className={cn(
                "rounded px-2.5 py-1",
                tab === t ? "bg-v2-surface-hover text-main" : "text-secondary",
              )}
            >
              {t === "settings" ? "設定" : "YAML"}
            </button>
          ))}
        </div>
        {tab === "settings" ? (
          <div className="relative flex-1">
            <MagnifyingGlassIcon className="absolute top-1/2 left-2.5 size-3.5 -translate-y-1/2 text-muted-foreground" />
            <Input
              size="sm"
              className="pl-8"
              value={query}
              placeholder={`在 ${service.name} 裡找，例如 image、probe`}
              onChange={(e) => setQuery(e.target.value)}
            />
          </div>
        ) : null}
      </div>
      {tab === "yaml" ? (
        <ServiceYaml item={item} service={service} state={state} />
      ) : (
        <>
          <div className="divide-y divide-v2-border">
            {shown.map((s) => (
              <SettingControl key={s.id} setting={s} state={state} />
            ))}
          </div>
          {long ? (
            <button
              type="button"
              className="type-meta self-start text-brand hover:underline"
              onClick={() => setAll(true)}
            >
              再顯示 {matched.length - SHORT_LIST} 項
            </button>
          ) : null}
          {rawHits.length > 0 ? (
            <div className="flex flex-col gap-1.5">
              <h3 className="type-meta font-medium text-secondary">YAML 裡符合的欄位</h3>
              {rawHits.slice(0, 20).map((l) => {
                const o = state.objects[l.object]!
                return (
                  <div
                    key={`${l.object}${pathText(l.path)}`}
                    className="grid grid-cols-1 gap-x-4 gap-y-1 sm:grid-cols-[minmax(0,1fr)_13rem] sm:items-center"
                  >
                    <span
                      className="type-meta truncate font-mono text-muted-foreground"
                      title={`${o.kind}/${o.metadata.name} ${pathText(l.path)}`}
                      translate="no"
                    >
                      {pathText(l.path).replace(/^spec\.template\.spec\./, "")}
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
          ) : null}
          {q !== "" && matched.length === 0 && rawHits.length === 0 ? (
            <p className="type-meta text-muted-foreground">
              {service.name} 裡沒有符合「{query}」的設定。可以到 YAML 直接改。
            </p>
          ) : null}
        </>
      )}
    </div>
  )
}

/** The service's objects as YAML. Edits apply when the text parses; lines unlike the template are marked. */
function ServiceYaml({
  item,
  service,
  state,
}: {
  item: Item
  service: Item["services"][number]
  state: State
}) {
  const render = () => service.objects.map((i) => stringify(state.objects[i])).join("---\n")
  const [text, setText] = useState(render)
  const [error, setError] = useState<string>()
  const before = new Set(service.objects.flatMap((i) => stringify(item.objects[i]).split("\n")))
  const changedLines = text.split("\n").filter((l) => l.trim() !== "" && l !== "---" && !before.has(l))
  const apply = (next: string) => {
    setText(next)
    try {
      const docs = parseAllDocuments(next).map((d) => d.toJS() as Obj)
      if (docs.length !== service.objects.length) throw new Error("物件數量要和原本一樣")
      const objects = [...state.objects]
      service.objects.forEach((i, n) => (objects[i] = docs[n]!))
      state.setObjects(objects)
      setError(undefined)
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e))
    }
  }
  return (
    <div className="flex flex-col gap-1.5">
      <textarea
        className="h-80 w-full rounded-md border border-v2-border bg-v2-surface p-3 font-mono text-xs leading-5 text-main"
        spellCheck={false}
        value={text}
        onChange={(e) => apply(e.target.value)}
      />
      {error ? (
        <p className="type-meta text-destructive">還沒套用：{error}</p>
      ) : changedLines.length > 0 ? (
        <p className="type-meta text-muted-foreground">
          和範本不同的有 {changedLines.length} 行，部署時照這份建立
        </p>
      ) : null}
    </div>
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
      <Footer />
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
