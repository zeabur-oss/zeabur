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
  "gitHubAppQuery",
  "manifestFormQuery",
  "conversionPlanQuery",
  "grantPlanQuery",
  "GitHubAppPlanQuery",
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
const routeQueries = new Map([
  ["projectQuery", "/service/page.tsx"],
  ["databasesQuery", "/database/page.route.ts"],
  ["objectStorageQuery", "/object-storage/page.route.ts"],
])

function isRouteQuery(name, file) {
  const route = routeQueries.get(name)
  return allowed.has(name) || (route !== undefined && file.endsWith(route))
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
        const restricted = (source) => /(^|\/)api\/(?:queries|github-app)(?:\.[jt]s)?$/.test(source)
        const report = (node) =>
          context.report({
            node,
            message: "Select the tab's data in routes/tab-data instead of reading a project query.",
          })
        return {
          ImportDeclaration(node) {
            if (!restricted(node.source.value)) return
            for (const spec of node.specifiers) {
              if (!allowedImport(spec, context.filename)) report(spec)
            }
          },
          ImportExpression(node) {
            // Dynamic imports expose the entire module, like namespace imports.
            const source = node.source
            const path =
              source.type === "TemplateLiteral" && !source.expressions.length
                ? source.quasis[0].value.cooked
                : source.value
            if (restricted(path)) report(node)
          },
        }
      },
    },
  },
}
