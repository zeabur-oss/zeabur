// The styles and copy patterns the web interface has given up (web/DESIGN.md): all-caps labels,
// wide letter-spacing, gradients, glass, Phosphor's `duotone` weight, focus rings and second
// focus outlines; a Kubernetes kind after a heading (`kube=`); a middle dot that joins facts.

const BANNED = /^(uppercase|tracking-wider|tracking-widest|bg-gradient-.*|backdrop-blur.*)$/
const FOCUS_RING = /^(focus-visible|focus|focus-within):-?(ring|outline)(-|$)/
const MIDDLE_DOT = String.fromCharCode(0xb7)
const CLASS_HELPERS = new Set(["cn", "cva", "clsx"])

function bannedToken(raw) {
  const token = raw.replaceAll("!", "")
  if (FOCUS_RING.test(token)) return token
  const bare = token.slice(token.lastIndexOf(":") + 1)
  return BANNED.test(bare) ? bare : null
}

function strings(node, out) {
  if (!node || typeof node.type !== "string") return
  if (node.type === "Literal" && typeof node.value === "string") out.push(node)
  else if (node.type === "TemplateElement") out.push(node)
  for (const key of Object.keys(node)) {
    if (key === "parent" || key === "loc" || key === "range") continue
    const child = node[key]
    if (Array.isArray(child)) child.forEach((item) => strings(item, out))
    else if (child && typeof child === "object") strings(child, out)
  }
}

function textOf(node) {
  return node.type === "TemplateElement" ? (node.value.cooked ?? node.value.raw) : node.value
}

const noBannedClass = {
  meta: {
    type: "problem",
    docs: { description: "Disallow the class tokens and icon weight the design has given up." },
  },
  create(context) {
    function check(root) {
      const found = []
      strings(root, found)
      for (const node of found) {
        for (const raw of textOf(node).split(/\s+/)) {
          const token = raw && bannedToken(raw)
          if (token) {
            context.report({ node, message: `\`${token}\` is a banned style (web/DESIGN.md).` })
          }
        }
      }
    }
    return {
      JSXAttribute(node) {
        if (node.name.type !== "JSXIdentifier" || !node.value) return
        if (node.name.name === "className") check(node.value)
        if (
          node.name.name === "weight" &&
          node.value.type === "Literal" &&
          node.value.value === "duotone"
        ) {
          context.report({
            node,
            message: "Phosphor's `duotone` weight is banned (web/DESIGN.md).",
          })
        }
      },
      CallExpression(node) {
        if (node.callee.type === "Identifier" && CLASS_HELPERS.has(node.callee.name)) {
          node.arguments.forEach(check)
        }
      },
      Property(node) {
        const key = node.key
        const name = key.type === "Identifier" ? key.name : key.value
        if (name === "weight" && node.value.type === "Literal" && node.value.value === "duotone") {
          context.report({
            node,
            message: "Phosphor's `duotone` weight is banned (web/DESIGN.md).",
          })
        }
      },
    }
  },
}

const noKubeHeading = {
  meta: {
    type: "problem",
    docs: { description: "Disallow `kube=` on Panel and Section." },
  },
  create(context) {
    return {
      JSXOpeningElement(node) {
        if (node.name.type !== "JSXIdentifier") return
        if (node.name.name !== "Panel" && node.name.name !== "Section") return
        for (const attr of node.attributes) {
          if (attr.type === "JSXAttribute" && attr.name.name === "kube") {
            context.report({
              node: attr,
              message:
                "A heading is plain words; the Kubernetes kind goes in the rows, a tooltip or the YAML tab.",
            })
          }
        }
      },
    }
  },
}

const noMiddleDot = {
  meta: {
    type: "problem",
    docs: { description: "Disallow a middle dot in copy." },
  },
  create(context) {
    const message = `A middle dot joins facts ("A ${MIDDLE_DOT} B"). Label each value, use t("common.sep") or set them apart by space.`
    return {
      Literal(node) {
        if (typeof node.value === "string" && node.value.includes(MIDDLE_DOT)) {
          context.report({ node, message })
        }
      },
      TemplateElement(node) {
        if ((node.value.cooked ?? node.value.raw).includes(MIDDLE_DOT))
          context.report({ node, message })
      },
      JSXText(node) {
        if (node.value.includes(MIDDLE_DOT)) context.report({ node, message })
      },
    }
  },
}

export default {
  meta: { name: "ui" },
  rules: {
    "no-banned-class": noBannedClass,
    "no-kube-heading": noKubeHeading,
    "no-middle-dot": noMiddleDot,
  },
}
