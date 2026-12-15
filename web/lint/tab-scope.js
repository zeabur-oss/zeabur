// Only object-scoped queries and cluster metadata may be imported directly.
// New queries default to requiring a projection in api/tab-data.
const allowed = new Set([
  "capabilitiesQuery",
  "certificateDatesQuery",
  "clusterIssuersQuery",
  "clusterQuery",
  "debugQuery",
  "evidenceQuery",
  "historyQuery",
  "logHistoryQuery",
  "logsQuery",
  "networkPresetsQuery",
  "nodesQuery",
  "objectQuery",
  "releasesQuery",
  "rolloutQuery",
  "serviceTimelineQuery",
  "taskRunsQuery",
  "traceQuery",
  "volumeRestoresQuery",
])

export default {
  meta: { name: "scope" },
  rules: {
    "tab-data": {
      meta: {
        type: "problem",
        docs: { description: "Keep project-wide queries out of service and store tabs." },
      },
      create(context) {
        return {
          ImportDeclaration(node) {
            if (!/(^|\/)api\/queries(?:\.[jt]s)?$/.test(node.source.value)) return
            for (const spec of node.specifiers) {
              const name = spec.imported?.name ?? spec.imported?.value
              if (name && (!name.endsWith("Query") || allowed.has(name))) continue
              // The route shell resolves the URL and checks shared resources before deletion.
              if (name === "projectQuery" && context.filename.endsWith("/service/page.tsx"))
                continue
              context.report({
                node: spec,
                message:
                  "Select the tab's data in api/tab-data instead of reading a project query.",
              })
            }
          },
        }
      },
    },
  },
}
