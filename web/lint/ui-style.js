// The styles and copy patterns the web interface has given up (web/DESIGN.md): all-caps labels,
// wide letter-spacing, gradients, glass, Phosphor's `duotone` weight, focus rings and second
// focus outlines; a Kubernetes kind after a heading (`kube=`); a middle dot that joins facts; a
// height or a card that is not the design system's.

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

// An object key written as a bare word (`cn({ uppercase: on })`) is a class name too.
function bareKey(node) {
  return node.type === "Property" && !node.computed && node.key.type === "Identifier"
    ? [node.key]
    : []
}

function textOf(node) {
  if (node.type === "Identifier") return node.name
  return node.type === "TemplateElement" ? (node.value.cooked ?? node.value.raw) : node.value
}

function unwrap(node) {
  return node?.type === "JSXExpressionContainer" ? node.expression : node
}

function isDuotone(node) {
  const value = unwrap(node)
  return value?.type === "Literal" && value.value === "duotone"
}

function isText(node) {
  return (
    node.type === "TemplateElement" || (node.type === "Literal" && typeof node.value === "string")
  )
}

function childNodes(node) {
  return Object.entries(node)
    .filter(([key]) => key !== "parent")
    .flatMap(([, child]) => (Array.isArray(child) ? child : [child]))
    .filter((child) => typeof child?.type === "string")
}

function ownText(node) {
  return isText(node) ? [node, ...bareKey(node)] : bareKey(node)
}

// The text nodes in `node`, following each identifier to the initialiser it names.
function textNodesIn(context, node, seen = new Set()) {
  if (!node || seen.has(node)) return []
  seen.add(node)
  const targets = [
    ...childNodes(node),
    ...(node.type === "Identifier" ? [definitionOf(context, node)] : []),
  ]
  return [...ownText(node), ...targets.flatMap((target) => textNodesIn(context, target, seen))]
}

// The initialiser of the `const` an identifier refers to, found through its scope.
function definitionOf(context, node) {
  let scope = context.sourceCode.getScope(node)
  while (scope) {
    const variable = scope.set.get(node.name)
    if (variable) return variable.defs[0]?.node.init
    scope = scope.upper
  }
  return undefined
}

// The plain name of an attribute or an element.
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

    // A class string declared apart (`const triggerClass = "..."`) is checked where a class
    // position names it.
    const named = new Set()
    const reported = new Set()

    function report(node) {
      if (reported.has(node)) return
      reported.add(node)
      for (const token of bannedTokens(textOf(node))) {
        context.report({ node, message: `\`${token}\` is a banned style (web/DESIGN.md).` })
      }
    }

    function checkText(node) {
      if (inClasses > 0) report(node)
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
        if (inClasses > 0) bareKey(node).forEach(report)
      },
      Identifier(node) {
        if (inClasses > 0) named.add(node)
      },
      Literal(node) {
        if (typeof node.value === "string") checkText(node)
      },
      TemplateElement: checkText,
      "Program:exit"() {
        for (const identifier of named) textNodesIn(context, identifier).forEach(report)
      },
    }
  },
}

// The tokens of an element's `className`, without their `sm:` or `hover:` part.
function classesOf(context, node) {
  const attribute = node.attributes.find(
    (a) => a.type === "JSXAttribute" && attributeName(a) === "className",
  )
  return textNodesIn(context, attribute?.value)
    .flatMap((text) => textOf(text).split(/\s+/))
    .map((token) => token.slice(token.lastIndexOf(":") + 1))
}

const CONTROLS = new Set(["a", "button", "input", "Link", "select", "textarea"])
const CONTROL_HEIGHT = /^h-(control|[6-9]|1[0-2])(\.5)?$/

const noOwnControlHeight = {
  meta: {
    type: "problem",
    docs: { description: "Disallow a height of its own on a link, a button or a field." },
  },
  create(context) {
    return {
      JSXOpeningElement(node) {
        if (!CONTROLS.has(node.name.name)) return
        const height = classesOf(context, node).find((token) => CONTROL_HEIGHT.test(token))
        if (height && height !== "h-control")
          context.report({
            node,
            message: `\`${height}\`: every control is \`h-control\` high. Use the design system's component, or \`h-control\` (web/DESIGN.md).`,
          })
      },
    }
  },
}

const isHtml = (node) => /^[a-z]/.test(attributeName(node) ?? "")

const isFrame = (classes) =>
  classes.includes("border") &&
  classes.includes("bg-card") &&
  classes.some((token) => /^rounded(-(?!full$)|$)/.test(token))

const noOwnFrame = {
  meta: {
    type: "problem",
    docs: { description: "Disallow a card built from its border, corners and background." },
  },
  create(context) {
    return {
      JSXOpeningElement(node) {
        if (isHtml(node) && isFrame(classesOf(context, node)))
          context.report({
            node,
            message:
              "Use `Card` of the design system instead of a frame of its own (web/DESIGN.md).",
          })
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

// A sentence's key is for display. Use the server's typed fields for decisions.
const KEY_NAMES = new Set(["key", "translationKey", "sentenceKey", "messageKey"])

function memberName(node) {
  if (node.type === "ChainExpression") return memberName(node.expression)
  if (node.type !== "MemberExpression") return undefined
  return node.computed ? node.property.value : node.property.name
}

// Follow local aliases too, as in `const cause = diagnosis.cause.key`.
function isKey(context, node) {
  if (node.type !== "Identifier") return KEY_NAMES.has(memberName(node))
  if (KEY_NAMES.has(node.name)) return true
  const init = definitionOf(context, node)
  return init && KEY_NAMES.has(memberName(init))
}

function dottedSuffix(suffix = {}) {
  const first = suffix.type === "TemplateLiteral" ? suffix.quasis[0] : suffix
  return isText(first) && textOf(first).startsWith(".")
}

const noTranslationKeySuffix = {
  meta: {
    type: "problem",
    docs: { description: "Disallow branching on the suffix of a translation key." },
  },
  create(context) {
    return {
      CallExpression(node) {
        const { callee } = node
        if (memberName(callee) !== "endsWith" || !dottedSuffix(node.arguments[0])) return
        if (isKey(context, callee.object)) {
          context.report({
            node,
            message:
              "Use a typed field such as remedy instead of matching a translation key by suffix.",
          })
        }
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
    "no-own-control-height": noOwnControlHeight,
    "no-own-frame": noOwnFrame,
    "no-translation-key-suffix": noTranslationKeySuffix,
  },
}
