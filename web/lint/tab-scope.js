// Only object-scoped queries and cluster metadata may be imported directly.
// New queries default to requiring a projection in routes/tab-data.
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

function allowedImport(spec, file) {
  if (!spec.imported) return false
  const name = spec.imported.name ?? spec.imported.value

  return !name.endsWith("Query") || isRouteQuery(name, file)
}

// The route shell resolves the URL and checks shared resources before deletion.
function isRouteQuery(name, file) {
  return allowed.has(name) || (name === "projectQuery" && file.endsWith("/service/page.tsx"))
}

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
              if (allowedImport(spec, context.filename)) continue
              context.report({
                node: spec,
                message:
                  "Select the tab's data in routes/tab-data instead of reading a project query.",
              })
            }
          },
        }
      },
    },
  },
}
