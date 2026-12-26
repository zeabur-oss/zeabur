import {
  copyFileSync,
  existsSync,
  mkdtempSync,
  readFileSync,
  renameSync,
  rmSync,
  writeFileSync,
} from "node:fs"
import { $ } from "bun"

const spec = "../crates/zeabur-api/openapi.yaml"
const out = "src/api"
const stamp = ".gen-api.hash"
const files = ["zeabur.ts", "rules.ts"]

const { packages } = Bun.JSONC.parse(readFileSync("../bun.lock", "utf8")) as {
  packages: Record<string, [string, ...unknown[]]>
}
const hash = new Bun.CryptoHasher("sha256")
for (const path of [spec, "orval.config.ts", "scripts/gen-rules.ts", import.meta.path]) {
  hash.update(readFileSync(path))
}
hash.update(packages.orval[0])
hash.update(packages.oxfmt[0])
const digest = hash.digest("hex")

if (
  !files.every((file) => existsSync(`${out}/${file}`)) ||
  !existsSync(`${out}/${stamp}`) ||
  readFileSync(`${out}/${stamp}`, "utf8") !== digest
) {
  const temp = mkdtempSync(".gen-api-")
  try {
    // Orval computes the import relative to the mutator, which must stay beside zeabur.ts.
    copyFileSync(`${out}/client.ts`, `${temp}/client.ts`)
    await $`ZEABUR_API_OUT=${temp} orval`
    await $`bun scripts/gen-rules.ts ${spec} ${temp}/rules.ts`
    await $`oxfmt ${temp}/zeabur.ts ${temp}/rules.ts`
    writeFileSync(`${temp}/${stamp}`, digest)
    for (const file of [...files, stamp]) renameSync(`${temp}/${file}`, `${out}/${file}`)
  } finally {
    rmSync(temp, { recursive: true, force: true })
  }
}
