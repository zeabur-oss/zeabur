// Writes the API client src/api/zeabur.ts (orval.config.ts) and the field rules src/api/rules.ts
// (gen-rules.ts) from the server's OpenAPI description, when a file they come from is newer than
// they are. Neither is committed: package.json runs this after an install and before each script
// that reads them.
// Usage: bun scripts/gen-api.ts, in web/
import { statSync } from "node:fs"
import { $ } from "bun"

const description = "../crates/zeabur-api/openapi.yaml"
const sources = [
  description,
  "orval.config.ts",
  "scripts/gen-api.ts",
  "scripts/gen-rules.ts",
  "../bun.lock", // orval's version
]
const client = "src/api/zeabur.ts"
const rules = "src/api/rules.ts"

const written = (file: string) => statSync(file, { throwIfNoEntry: false })?.mtimeMs ?? 0

// The rules are written last. orval leaves a client that stays the same as it is, date included.
if (!written(client) || written(rules) < Math.max(...sources.map(written))) {
  await $`bun --bun run orval --log-level error`
  await $`bun scripts/gen-rules.ts ${description} ${rules}`
}
