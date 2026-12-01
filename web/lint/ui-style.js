// The styles and copy patterns the web interface has given up (web/DESIGN.md): all-caps labels,
// wide letter-spacing, gradients, glass, Phosphor's `duotone` weight, focus rings and second
// focus outlines; a Kubernetes kind after a heading (`kube=`); a middle dot that joins facts.

const BANNED = /^(uppercase|tracking-wider|tracking-widest|bg-gradient-.*|backdrop-blur.*)$/
const FOCUS_RING = /(^|:)(focus-visible|focus|focus-within):-?(ring|outline)(-|$)/
const MIDDLE_DOT = String.fromCharCode(0xb7)
const HEADINGS = new Set(["Panel", "Section"])
const KUBE_MESSAGE =
  "A heading is plain words; the Kubernetes kind goes in the rows, a tooltip or the YAML tab."
const CLASS_HELPERS = new Set(["cn", "cva", "clsx"])

function bannedToken(raw) {
  if (!raw) return null
  const token = raw.replaceAll("!", "")
  if (FOCUS_RING.test(token)) return token
  const bare = token.slice(token.lastIndexOf(":") + 1)
  return BANNED.test(bare) ? bare : null
}

function bannedTokens(text) {
  return text.split(/\s+/).map(bannedToken).filter(Boolean)
}

function textOf(node) {
  return node.type === "TemplateElement" ? (node.value.cooked ?? node.value.raw) : node.value
}

function unwrap(node) {
  return node?.type === "JSXExpressionContainer" ? node.expression : node
}

function isDuotone(node) {
  const value = unwrap(node)
  return value?.type === "Literal" && value.value === "duotone"
}

function attributeName(node) {
  return node.name.type === "JSXIdentifier" ? node.name.name : null
}

function propertyName(node) {
  return node.key.type === "Identifier" ? node.key.name : node.key.value
}

const noBannedClass = {
  meta: {
    type: "problem",
    docs: { description: "Disallow the class tokens and icon weight the design has given up." },
  },
  create(context) {
    // Inside a `className` value or the arguments of `cn()`, `cva()` or `clsx()`.
    let inClasses = 0
    const enter = () => void (inClasses += 1)
    const leave = () => void (inClasses -= 1)
    const isHelper = (node) =>
      node.callee.type === "Identifier" && CLASS_HELPERS.has(node.callee.name)
    const isClassName = (node) => attributeName(node) === "className"
    const duotone = (node) =>
      context.report({ node, message: "Phosphor's `duotone` weight is banned (web/DESIGN.md)." })

    function checkText(node) {
      if (inClasses === 0) return
      for (const token of bannedTokens(textOf(node))) {
        context.report({ node, message: `\`${token}\` is a banned style (web/DESIGN.md).` })
      }
    }

    return {
      JSXAttribute(node) {
        if (isClassName(node)) enter()
        else if (attributeName(node) === "weight" && isDuotone(node.value)) duotone(node)
      },
      "JSXAttribute:exit"(node) {
        if (isClassName(node)) leave()
      },
      CallExpression(node) {
        if (isHelper(node)) enter()
      },
      "CallExpression:exit"(node) {
        if (isHelper(node)) leave()
      },
      Property(node) {
        if (propertyName(node) === "weight" && isDuotone(node.value)) duotone(node)
      },
      Literal(node) {
        if (typeof node.value === "string") checkText(node)
      },
      TemplateElement: checkText,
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
        if (!HEADINGS.has(node.name.name)) return
        for (const attr of node.attributes.filter((a) => a.type === "JSXAttribute")) {
          if (attr.name.name === "kube") context.report({ node: attr, message: KUBE_MESSAGE })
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
