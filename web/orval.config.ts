import { defineConfig } from "orval"

const out = process.env.ZEABUR_API_OUT ?? "src/api"

export default defineConfig({
  zeabur: {
    input: "../crates/zeabur-api/openapi.yaml",
    output: {
      target: `${out}/zeabur.ts`,
      client: "fetch",
      mode: "single",
      urlEncodeParameters: true,
      override: {
        mutator: { path: `${out}/client.ts`, name: "zeaburFetch" },
        fetch: { includeHttpResponseReturnType: false },
        useTypeOverInterfaces: true,
        // log-stream.ts uses EventSource with the generated URL. zeaburFetch decodes JSON.
        operations: {
          followPodLogs: { contentType: { exclude: ["text/event-stream"] } },
        },
      },
    },
  },
})
