// The demo server (crates/zeabur-api/examples/demo.rs), for the browser tests and the screenshots.
import { spawn } from "node:child_process"
import { once } from "node:events"
import { createInterface } from "node:readline"

export type Server = { url: string; stop: () => Promise<void> }

/** Starts the demo server at `program`, with `env` added to this process's environment. It binds
 * port 0 itself, so the system hands it a free port. */
export async function startDemo(
  program: string,
  env: Record<string, string> = {},
): Promise<Server> {
  const child = spawn(program, [], {
    env: { ...process.env, ...env, ZEABUR_DEMO_ADDR: "127.0.0.1:0" },
    stdio: ["ignore", "pipe", "pipe"],
  })
  let log = ""
  child.stderr.on("data", (chunk) => (log += chunk))
  const exited = new Promise((done) => child.once("exit", done))
  const stop = async () => {
    child.kill()
    await exited
  }
  // It prints the address it listens on as its first line.
  const [line] = await Promise.race([
    once(createInterface({ input: child.stdout }), "line"),
    exited.then(() => [undefined]),
  ])
  const url = /^listening on (http:\/\/\S+)$/.exec(line ?? "")?.[1]
  if (!url) {
    await stop()
    throw new Error(
      `the demo server did not start (${JSON.stringify(env)}):\n${line ?? ""}\n${log}`,
    )
  }
  return { url, stop }
}
