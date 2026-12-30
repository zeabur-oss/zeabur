import { readYaml, writeYaml } from "@/lib/yaml"

type MapValue = Record<string, unknown>
type Operation =
  | { op: "replace" | "test" | "add"; path: string; value: unknown }
  | { op: "remove"; path: string }
function map(value: unknown): value is MapValue {
  return !!value && typeof value === "object" && !Array.isArray(value)
}
function equal(a: unknown, b: unknown): boolean {
  if (map(a) && map(b))
    return (
      Object.keys(a).length === Object.keys(b).length &&
      Object.keys(a).every((k) => Object.hasOwn(b, k) && equal(a[k], b[k]))
    )
  if (Array.isArray(a) && Array.isArray(b))
    return a.length === b.length && a.every((v, i) => equal(v, b[i]))
  return a === b
}
function pointer(key: string) {
  return key.replaceAll("~", "~0").replaceAll("/", "~1")
}
export function fieldPointer(path: (string | number)[]) {
  return "/" + path.map((k) => pointer(String(k))).join("/")
}

function sameNames(old: unknown[], next: unknown[]) {
  const names = old.map((v) => (map(v) ? v.name : undefined))
  return (
    old.length === next.length &&
    new Set(names).size === names.length &&
    names.every((n, i) => typeof n === "string" && map(next[i]) && next[i].name === n)
  )
}

function own(obj: MapValue, key: string) {
  return Object.hasOwn(obj, key) ? obj[key] : undefined
}

/** RFC 6902 with a test before addressing each named array item by index. */
export function operations(base: string, text: string, pins: string[] = []): Operation[] {
  const out: Operation[] = []
  function visit(old: unknown, next: unknown, path: string) {
    if (old === undefined) {
      out.push({ op: "add", path, value: next })
      return
    }
    if (next === undefined) {
      out.push({ op: "remove", path })
      return
    }
    if (map(old) && map(next)) {
      for (const key of new Set([...Object.keys(old), ...Object.keys(next)])) {
        visit(own(old, key), own(next, key), path + "/" + pointer(key))
      }
      return
    }
    if (Array.isArray(old) && Array.isArray(next) && sameNames(old, next)) {
      namedItems(old, next, path)
      return
    }
    replace(old, next, path)
  }
  function replace(old: unknown, next: unknown, path: string) {
    if (equal(old, next) && !pins.includes(path)) return
    if (Array.isArray(old)) out.push({ op: "test", path, value: old })
    out.push({ op: "replace", path, value: next })
  }
  function namedItems(old: unknown[], next: unknown[], path: string) {
    old.forEach((item, i) => {
      const start = out.length
      const current = path + "/" + i
      visit(item, next[i], current)
      if (out.length !== start)
        out.splice(start, 0, {
          op: "test",
          path: current + "/name",
          value: map(item) ? item.name : undefined,
        })
    })
  }
  const before: unknown = readYaml(base)
  const after: unknown = readYaml(text)
  check(map(before) && map(after))
  visit(before, after, "")
  return out
}

function check(valid: unknown): asserts valid {
  if (!valid) throw new Error("JSON Patch")
}

function resolveField(doc: unknown, path: string, testing: boolean, tested: Set<string>) {
  const parts = path
    .slice(1)
    .split("/")
    .map((k) => k.replaceAll("~1", "/").replaceAll("~0", "~"))
  const key = parts.pop()
  check(key !== undefined)
  let parent: unknown = doc
  let prefix = ""
  for (const part of parts) {
    prefix += "/" + pointer(part)
    if (Array.isArray(parent)) {
      check(/^(0|[1-9]\d*)$/.test(part) && Number(part) < parent.length)
      check(tested.has(prefix + "/name") || (testing && path === prefix + "/name"))
      parent = parent[Number(part)]
    } else {
      check(map(parent) && Object.hasOwn(parent, part))
      parent = parent[part]
    }
  }
  check(map(parent))
  return { parent, key }
}

/** The editable subset changes map fields only. Array position alone is never an identity. */
export function applyOperations(base: string, source: string) {
  const doc: unknown = readYaml(base)
  const patch: unknown = readYaml(source)
  check(Array.isArray(patch) && patch.length <= 1024)
  const pins: string[] = []
  const tested = new Set<string>()
  for (const item of patch) {
    check(
      map(item) &&
        typeof item.path === "string" &&
        item.path.startsWith("/") &&
        !/~(?![01])/.test(item.path),
    )
    const path = item.path
    const { parent, key } = resolveField(doc, path, item.op === "test", tested)
    const exists = Object.hasOwn(parent, key)
    check(exists || item.op === "add")
    if (item.op === "remove") {
      delete parent[key]
      continue
    }
    check(Object.hasOwn(item, "value"))
    if (item.op === "test") {
      check(equal(parent[key], item.value))
      tested.add(path)
      continue
    }
    check(item.op === "replace" || item.op === "add")
    if (exists && equal(parent[key], item.value)) pins.push(path)
    Object.defineProperty(parent, key, {
      value: item.value,
      enumerable: true,
      configurable: true,
      writable: true,
    })
  }
  const text = writeYaml(doc)
  // Refuse to silently discard a hand-written test or change the order of dependent operations.
  check(equal(operations(base, text, pins), patch))
  return { text, pins }
}
