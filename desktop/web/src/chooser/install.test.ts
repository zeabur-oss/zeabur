import { clearMocks, mockIPC } from "@tauri-apps/api/mocks"
import { afterEach, beforeEach, expect, it } from "bun:test"

import { check, install, snapshot, type Available } from "./updates"

const release = (version: string): Available => ({ version, current: "0.3.0", install: "inPlace" })

beforeEach(() => {
  globalThis.window ??= globalThis as typeof globalThis & Window
})
afterEach(() => clearMocks())

it("shows the release found now when the confirmed one is no longer it", async () => {
  let found = release("0.4.0")
  const installed: string[] = []
  mockIPC((command, args) => {
    if (command !== "install_update") return found
    const { version } = args as { version: string }
    if (version !== found.version) throw "changed"
    installed.push(version)
  })
  await check()
  found = release("0.4.1")
  await install()
  expect(installed).toEqual([])
  expect(snapshot()).toMatchObject({
    update: found,
    open: true,
    installing: false,
    installFailed: false,
  })
  await install()
  expect(installed).toEqual(["0.4.1"])
})
