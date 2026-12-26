// A read that fails after it once worked keeps its data on the page, so what shows an error in
// place of content asks `reading(query)` (web/src/api/client.ts), or `isUnread(query)`, not
// `query.isError`. A plan is read once, and one that fails must not be applied, so a query named
// `plan` is left alone.
const MESSAGE =
  "A failed poll would take the place of what the page already read. Use `reading(query)`."

const isQuery = (node) =>
  node?.type === "CallExpression" && /^use(Infinite)?Query$/.test(node.callee.name ?? "")

/** The declaration behind a name. */
function declared(context, node) {
  for (let scope = context.sourceCode.getScope(node); scope; scope = scope.upper) {
    const found = scope.set.get(node.name)
    if (found) return found.defs[0]?.node
  }
  return undefined
}

const isFailure = (key) => key?.name === "isError" || key?.name === "error"

/** `read.isError` or `read.error` of a query kept under one name. */
function ofQuery(context, { object, property }) {
  if (!isFailure(property) || object.name === "plan") return false
  return isQuery(declared(context, object)?.init)
}

/** `error` taken out of a query: `const { error } = useQuery(…)`. */
function takenOut(context, node) {
  const from = declared(context, node)
  if (from?.id?.type !== "ObjectPattern" || !isQuery(from.init)) return false
  return from.id.properties.some((p) => isFailure(p.key) && p.value?.name === node.name)
}

const lateBy = {
  LogicalExpression: (context, { left, right }) =>
    isLateError(context, left) || isLateError(context, right),
  MemberExpression: ofQuery,
  Identifier: takenOut,
}
const isLateError = (context, node) => lateBy[node.type]?.(context, node) ?? false

const inside = {
  BlockStatement: (node) => node.body,
  ReturnStatement: (node) => [node.argument],
  ConditionalExpression: (node) => [node.consequent, node.alternate],
}
const parts = (node) => inside[node?.type]?.(node) ?? []
const showsJsx = (node) => /^JSX(Element|Fragment)$/.test(node?.type) || parts(node).some(showsJsx)

const rule = {
  meta: {
    type: "problem",
    docs: { description: "Disallow an error in place of data that a query still holds." },
  },
  create(context) {
    const check = (node) => {
      if (showsJsx(node.consequent) && isLateError(context, node.test))
        context.report({ node: node.test, message: MESSAGE })
    }
    return { IfStatement: check, ConditionalExpression: check }
  },
}

export default { meta: { name: "reads" }, rules: { "no-late-error": rule } }
