// A file's text in CodeMirror 6, its own chunk. The view is made once per mount; `label` and
// `readOnly` are read once, and `text` replaces what the editor holds when it is another text.
import { defaultKeymap, history, historyKeymap, indentWithTab } from "@codemirror/commands"
import { HighlightStyle, StreamLanguage, syntaxHighlighting } from "@codemirror/language"
import { EditorState } from "@codemirror/state"
import {
  EditorView,
  highlightActiveLine,
  highlightSpecialChars,
  keymap,
  lineNumbers,
} from "@codemirror/view"
import { tags } from "@lezer/highlight"
import { useEffect, useRef, useState } from "react"

const words =
  /^(?:import|from|const|let|var|function|return|export|default|if|else|for|while|await|async|new|class|def|fn|func|package|true|false|null|FROM|WORKDIR|COPY|RUN|CMD|ENV|EXPOSE|ENTRYPOINT)\b/

const tokens: [RegExp, string | null][] = [
  [/^(?:\/\/|#).*/, "comment"],
  [/^<\/?[a-z!][\w-]*|^\/?>/i, "keyword"],
  [/^"[^"]*"(?=\s*:)|^[\w.-]+(?=:\s|:$|\s=\s)/, "propertyName"],
  [/^(["'`]).*?\1/, "string"],
  [words, "keyword"],
  [/^\d[\d.]*\b/, "number"],
  [/^\w+/, null],
]

/** Colours what most text formats share; no language is told apart. */
const language = StreamLanguage.define({
  token(stream) {
    if (stream.eatSpace()) return null
    const found = tokens.find(([shape]) => stream.match(shape))
    if (!found) stream.next()
    return found?.[1] ?? null
  },
})

const colours = HighlightStyle.define([
  { tag: tags.keyword, color: "var(--violet-accent)" },
  { tag: tags.string, color: "var(--ok-strong)" },
  { tag: tags.number, color: "var(--info-strong)" },
  { tag: tags.propertyName, color: "var(--foreground)" },
  { tag: tags.comment, color: "var(--muted-foreground)", fontStyle: "italic" },
])

const theme = EditorView.theme({
  "&": {
    height: "100%",
    backgroundColor: "transparent",
    color: "var(--foreground)",
    fontSize: "0.8125rem",
  },
  "&.cm-focused": { outline: "none" },
  ".cm-scroller": { fontFamily: "var(--font-mono)", lineHeight: "1.5rem" },
  ".cm-content": { padding: "0.75rem 0", caretColor: "var(--foreground)" },
  ".cm-line": { padding: "0 1rem 0 0.5rem" },
  ".cm-gutters": {
    backgroundColor: "transparent",
    color: "var(--muted-foreground)",
    border: "none",
    paddingLeft: "0.5rem",
  },
  ".cm-activeLine, .cm-activeLineGutter": { backgroundColor: "transparent" },
  "&.cm-focused .cm-activeLine, &.cm-focused .cm-activeLineGutter": {
    backgroundColor: "var(--muted)",
  },
  "&.cm-focused .cm-selectionBackground, .cm-selectionBackground, ::selection": {
    backgroundColor: "var(--brand-soft)",
  },
})

export function Code({
  label,
  text,
  readOnly = false,
  onChange,
}: {
  label: string
  text: string
  readOnly?: boolean
  onChange: (text: string) => void
}) {
  const view = useRef<EditorView>(null)
  const tell = useRef(onChange)
  useEffect(() => {
    tell.current = onChange
  }, [onChange])
  const [attach] = useState(() => (parent: HTMLDivElement) => {
    const made = new EditorView({
      parent,
      state: EditorState.create({
        doc: text,
        extensions: [
          lineNumbers(),
          highlightActiveLine(),
          highlightSpecialChars(),
          history(),
          language,
          syntaxHighlighting(colours),
          theme,
          // Other line ends stay in the text, so that a save does not change them.
          EditorState.lineSeparator.of("\n"),
          EditorView.clipboardInputFilter.of((pasted) => pasted.replace(/\r\n?/g, "\n")),
          EditorState.readOnly.of(readOnly),
          EditorView.contentAttributes.of({ "aria-label": label }),
          keymap.of([...defaultKeymap, ...historyKeymap, indentWithTab]),
          EditorView.updateListener.of((update) => {
            if (update.docChanged) tell.current(update.state.doc.toString())
          }),
        ],
      }),
    })
    view.current = made
    return () => {
      made.destroy()
      view.current = null
    }
  })
  useEffect(() => {
    const state = view.current?.state
    if (!state || state.doc.toString() === text) return
    view.current?.dispatch({ changes: { from: 0, to: state.doc.length, insert: text } })
  }, [text])
  return <div ref={attach} className="h-full min-h-0 overflow-hidden" />
}
