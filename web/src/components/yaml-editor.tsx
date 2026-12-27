// A YAML editor: CodeMirror 6 with the YAML language, line numbers, undo and Tab to indent. It is
// its own chunk, loaded only when a person starts editing, so reading YAML costs nothing extra.
// The view is made once per mount by a stable ref callback (React 19 runs its cleanup on
// unmount). `initial`, `label`, `size`, `readOnly`, `onChange` and `onPause` are read once: pass a
// state setter as `onChange`.
// `marks` tint lines with a problem: the line in its tone, a dot in a gutter of its own and the
// message at the end of the line; the page around the editor says the same for screen readers.
// `assist` suggests fields and values from the kind's schema (yaml-assist.ts).
import { closeCompletion, completionKeymap, completionStatus } from "@codemirror/autocomplete"
import { defaultKeymap, history, historyKeymap, indentWithTab } from "@codemirror/commands"
import { yaml } from "@codemirror/lang-yaml"
import {
  bracketMatching,
  HighlightStyle,
  indentOnInput,
  indentService,
  syntaxHighlighting,
} from "@codemirror/language"
import {
  EditorState,
  RangeSet,
  RangeSetBuilder,
  StateEffect,
  StateField,
  type Text,
} from "@codemirror/state"
import {
  Decoration,
  type DecorationSet,
  EditorView,
  gutter,
  GutterMarker,
  highlightActiveLine,
  keymap,
  lineNumbers,
  ViewPlugin,
  WidgetType,
} from "@codemirror/view"
import { tags } from "@lezer/highlight"
import { useEffect, useRef, useState } from "react"

import { assistance, type Assist } from "@/components/yaml-assist"

// The same reading as the YAML view: keys and punctuation muted, values plain, comments quiet.
/** A line under a field that has no value yet starts one level in. */
const underField = indentService.of((context, at) => {
  const { text } = context.lineAt(at, -1)
  const field = /^( *(?:- +)*)[\w./"'-]+: *$/.exec(text)
  return field?.[1] === undefined ? undefined : field[1].length + 2
})

const highlight = HighlightStyle.define([
  {
    tag: [tags.propertyName, tags.definition(tags.propertyName)],
    color: "var(--muted-foreground)",
  },
  { tag: [tags.punctuation, tags.separator, tags.meta], color: "var(--muted-foreground)" },
  { tag: tags.comment, color: "var(--muted-foreground)", fontStyle: "italic" },
  {
    tag: [tags.string, tags.number, tags.bool, tags.null, tags.keyword],
    color: "var(--foreground)",
  },
])

// Colours come from the page's tokens, so light and dark follow the theme.
const theme = EditorView.theme({
  "&": {
    backgroundColor: "var(--card)",
    color: "var(--foreground)",
    fontSize: "0.75rem",
  },
  ".cm-scroller": { fontFamily: "var(--font-mono)", lineHeight: "1.25rem" },
  ".cm-content": { caretColor: "var(--foreground)", padding: "0.75rem 0" },
  ".cm-activeLine, .cm-activeLineGutter": { backgroundColor: "transparent" },
  ".cm-gutters": {
    backgroundColor: "transparent",
    color: "var(--muted-foreground)",
    border: "none",
  },
  "&.cm-focused .cm-activeLine, &.cm-focused .cm-activeLineGutter": {
    backgroundColor: "var(--muted)",
  },
  "&.cm-focused .cm-selectionBackground, .cm-selectionBackground, ::selection": {
    backgroundColor: "var(--brand-soft)",
  },
  ".cm-line.cm-mark-fail": { backgroundColor: "var(--fail-soft)" },
  ".cm-line.cm-mark-warn": { backgroundColor: "var(--warn-soft)" },
  ".cm-mark-note": { fontFamily: "var(--font-sans)", paddingLeft: "1.5rem" },
  ".cm-mark-note-fail": { color: "var(--fail-strong)" },
  ".cm-mark-note-warn": { color: "var(--warn-strong)" },
  ".cm-mark-gutter": { width: "0.875rem", paddingLeft: "0.375rem" },
  ".cm-mark-dot": {
    display: "inline-block",
    width: "0.5rem",
    height: "0.5rem",
    borderRadius: "9999px",
    verticalAlign: "middle",
  },
  ".cm-mark-text": {
    textDecoration: "underline wavy",
    textUnderlineOffset: "3px",
  },
  ".cm-mark-text-fail": { textDecorationColor: "var(--fail)" },
  ".cm-mark-text-warn": { textDecorationColor: "var(--warn)" },
  ".cm-tooltip": {
    backgroundColor: "var(--popover)",
    color: "var(--popover-foreground)",
    border: "1px solid var(--border)",
    borderRadius: "0.5rem",
    boxShadow: "var(--shadow-md)",
    fontFamily: "var(--font-sans)",
    fontSize: "0.75rem",
  },
  ".cm-tooltip.cm-tooltip-autocomplete": { padding: "0.25rem" },
  ".cm-tooltip.cm-tooltip-autocomplete > ul": {
    fontFamily: "var(--font-mono)",
    maxHeight: "16rem",
  },
  ".cm-tooltip.cm-tooltip-autocomplete > ul > li": {
    display: "flex",
    alignItems: "center",
    gap: "1rem",
    padding: "0.25rem 0.5rem",
    borderRadius: "0.25rem",
    lineHeight: "1rem",
  },
  ".cm-tooltip.cm-tooltip-autocomplete > ul > li[aria-selected]": {
    backgroundColor: "var(--muted)",
    color: "var(--foreground)",
  },
  ".cm-completionMatchedText": { textDecoration: "none", fontWeight: "600" },
  ".cm-completionDetail": {
    marginLeft: "auto",
    fontFamily: "var(--font-sans)",
    fontStyle: "normal",
    color: "var(--muted-foreground)",
  },
  ".cm-tooltip.cm-completionInfo, .cm-field-tip": {
    maxWidth: "22rem",
    padding: "0.5rem 0.75rem",
    lineHeight: "1.125rem",
    whiteSpace: "pre-line",
  },
  ".cm-field-tip-name": { fontFamily: "var(--font-mono)", fontWeight: "600" },
  ".cm-field-tip-type": { marginLeft: "0.5rem", color: "var(--muted-foreground)" },
  ".cm-mark-dot-fail": { backgroundColor: "var(--fail)" },
  ".cm-mark-dot-warn": { backgroundColor: "var(--warn)" },
})

const framed = EditorView.theme({
  "&": { borderRadius: "0.75rem", border: "1px solid var(--border)" },
  "&.cm-focused": { outline: "2px solid var(--ring)", outlineOffset: "1px" },
})

// A page edits a whole object; a form field one value; a card has a frame and a header of its own.
const heights = {
  page: [framed, EditorView.theme({ ".cm-scroller": { minHeight: "24rem" } })],
  field: [framed, EditorView.theme({ ".cm-scroller": { minHeight: "6rem" } })],
  card: [
    EditorView.theme({
      "&": { height: "100%" },
      // The card shows the focus.
      "&.cm-focused": { outline: "none" },
    }),
  ],
}

/** How long a person stops typing before the text is judged. */
const PAUSE = 600

/** Calls `onPause` with the text once typing stops, but not while suggestions are open. Leaving the
 * editor ends the typing too. */
function pause(onPause: (text: string) => void) {
  let timer: number | undefined
  const wait = (view: EditorView) => {
    window.clearTimeout(timer)
    timer = window.setTimeout(() => {
      if (completionStatus(view.state) === null) stopped(view)
      else wait(view)
    }, PAUSE)
  }
  const stopped = (view: EditorView) => {
    timer = undefined
    onPause(view.state.doc.toString())
  }
  return [
    EditorView.updateListener.of((update) => {
      if (update.docChanged) wait(update.view)
    }),
    ViewPlugin.define((view) => ({
      destroy: () => {
        if (timer === undefined) return
        window.clearTimeout(timer)
        stopped(view)
      },
    })),
  ]
}

export interface LineMark {
  /** From 1. */
  line: number
  tone: "fail" | "warn"
  message: string
  /** The text to underline, as offsets. */
  from?: number
  to?: number
}

/** What a page may do to the editor once it is made. */
export interface YamlEditorHandle {
  /** Moves the cursor to `line`, scrolls it into view and focuses the editor. */
  jump: (line: number) => void
  /** Replaces the whole text, as an edit the person can undo. */
  replace: (text: string) => void
  /** Replaces `from` to `to`, as an edit the person can undo, and focuses the editor. */
  correct: (from: number, to: number, text: string) => void
}

class Note extends WidgetType {
  readonly text: string
  readonly tone: LineMark["tone"]
  constructor(text: string, tone: LineMark["tone"]) {
    super()
    this.text = text
    this.tone = tone
  }
  override eq(other: Note) {
    return other.text === this.text && other.tone === this.tone
  }
  toDOM() {
    const span = document.createElement("span")
    span.className = `cm-mark-note cm-mark-note-${this.tone}`
    span.setAttribute("aria-hidden", "true")
    span.textContent = this.text
    return span
  }
}

class Dot extends GutterMarker {
  readonly tone: LineMark["tone"]
  constructor(tone: LineMark["tone"]) {
    super()
    this.tone = tone
  }
  override eq(other: Dot) {
    return other.tone === this.tone
  }
  override toDOM() {
    const span = document.createElement("span")
    span.className = `cm-mark-dot cm-mark-dot-${this.tone}`
    return span
  }
}

interface Marked {
  lines: DecorationSet
  dots: RangeSet<GutterMarker>
}

/** One mark per line, a failure over a note, in the order of the lines. */
function byLine(doc: Text, marks: readonly LineMark[]): LineMark[] {
  const held = new Map<number, LineMark>()
  for (const mark of marks) {
    if (mark.line < 1 || mark.line > doc.lines) continue
    const other = held.get(mark.line)
    if (!other || (other.tone === "warn" && mark.tone === "fail")) held.set(mark.line, mark)
  }
  return [...held.values()].toSorted((a, b) => a.line - b.line)
}

function marking(doc: Text, marks: readonly LineMark[]): Marked {
  const lines = new RangeSetBuilder<Decoration>()
  const dots = new RangeSetBuilder<GutterMarker>()
  for (const mark of byLine(doc, marks)) {
    const line = doc.line(mark.line)
    lines.add(line.from, line.from, Decoration.line({ class: `cm-mark-${mark.tone}` }))
    const from = Math.max(mark.from ?? line.to, line.from)
    const to = Math.min(mark.to ?? from, line.to)
    if (from < to)
      lines.add(from, to, Decoration.mark({ class: `cm-mark-text cm-mark-text-${mark.tone}` }))
    lines.add(
      line.to,
      line.to,
      Decoration.widget({ widget: new Note(mark.message, mark.tone), side: 1 }),
    )
    dots.add(line.from, line.from, new Dot(mark.tone))
  }
  return { lines: lines.finish(), dots: dots.finish() }
}

const setMarks = StateEffect.define<readonly LineMark[]>()

const marked = StateField.define<Marked>({
  create: () => ({ lines: Decoration.none, dots: RangeSet.empty }),
  update(value, transaction) {
    let next = {
      lines: value.lines.map(transaction.changes),
      dots: value.dots.map(transaction.changes),
    }
    for (const effect of transaction.effects)
      if (effect.is(setMarks)) next = marking(transaction.state.doc, effect.value)
    return next
  },
  provide: (field) => EditorView.decorations.from(field, (value) => value.lines),
})

export function YamlEditor({
  initial,
  label,
  onChange,
  marks,
  onReady,
  onPause,
  assist,
  readOnly = false,
  size = "page",
}: {
  /** The text to start from. */
  initial: string
  label: string
  /** Called with the whole text after each edit; a state setter. */
  onChange: (text: string) => void
  marks?: readonly LineMark[]
  /** Receives the handle once the editor is made. */
  onReady?: (handle: YamlEditorHandle) => void
  /** Called with the whole text once the person stops typing. */
  onPause?: (text: string) => void
  /** What to suggest from; suggestions come only with it. */
  assist?: Assist
  /** Shows the text to read and copy. */
  readOnly?: boolean
  size?: keyof typeof heights
}) {
  const view = useRef<EditorView | null>(null)
  const assisting = useRef(assist)
  useEffect(() => {
    assisting.current = assist
  }, [assist])
  // One callback for the component's life: a new one each render would remake the view.
  const [mount] = useState(() => (host: HTMLDivElement | null) => {
    if (!host) return
    // CodeMirror adds its styles in a <style> element in <head>, which the page's Content
    // Security Policy allows (`style-src 'unsafe-inline'`; web/DESIGN.md, "Content Security
    // Policy").
    const made = new EditorView({
      parent: host,
      state: EditorState.create({
        doc: initial,
        extensions: [
          marked,
          gutter({
            class: "cm-mark-gutter",
            markers: (v) => v.state.field(marked).dots,
          }),
          lineNumbers(),
          history(),
          indentOnInput(),
          underField,
          bracketMatching(),
          highlightActiveLine(),
          syntaxHighlighting(highlight),
          yaml(),
          assist ? assistance(() => assisting.current) : [],
          keymap.of([...completionKeymap, indentWithTab, ...defaultKeymap, ...historyKeymap]),
          EditorView.contentAttributes.of({
            "aria-label": label,
            ...(readOnly ? { tabindex: "0", "aria-readonly": "true" } : {}),
          }),
          readOnly ? [EditorState.readOnly.of(true), EditorView.editable.of(false)] : [],
          EditorView.updateListener.of((update) => {
            if (update.docChanged) onChange(update.state.doc.toString())
          }),
          onPause ? pause(onPause) : [],
          theme,
          heights[size],
        ],
      }),
    })
    view.current = made
    onReady?.({
      jump: (n) => {
        const doc = made.state.doc
        const line = doc.line(Math.min(Math.max(n, 1), doc.lines))
        made.dispatch({ selection: { anchor: line.from }, scrollIntoView: true })
        made.focus()
      },
      replace: (text) =>
        made.dispatch({ changes: { from: 0, to: made.state.doc.length, insert: text } }),
      correct: (from, to, text) => {
        closeCompletion(made)
        made.dispatch({
          changes: { from, to, insert: text },
          selection: { anchor: from + text.length },
          scrollIntoView: true,
        })
        made.focus()
      },
    })
    return () => {
      view.current = null
      made.destroy()
    }
  })
  useEffect(() => {
    view.current?.dispatch({ effects: setMarks.of(marks ?? []) })
  }, [marks])
  return (
    <div
      ref={mount}
      translate="no"
      className={size === "card" ? "min-h-0 min-w-0 flex-1" : "min-w-0"}
    />
  )
}
