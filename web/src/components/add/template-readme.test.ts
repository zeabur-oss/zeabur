import { describe, expect, test } from "bun:test"

import { createElement } from "react"
import { renderToStaticMarkup } from "react-dom/server"

import type { ReadmeBlock } from "@/api/zeabur"
import { Readme } from "@/components/add/template-readme"

const text = (text: string) => ({ type: "text" as const, text })

const render = (blocks: ReadmeBlock[]) => renderToStaticMarkup(createElement(Readme, { blocks }))

describe("A template README", () => {
  test("renders every node of the tree", () => {
    const html = render([
      { type: "heading", level: 2, content: [text("Getting started")] },
      {
        type: "paragraph",
        content: [
          text("Open "),
          { type: "strong", content: [text("Overview")] },
          text(", then "),
          { type: "emphasis", content: [text("Logs")] },
          { type: "lineBreak" },
          { type: "link", href: "https://ghost.org/docs/", content: [text("Ghost")] },
          { type: "code", code: "kubectl" },
        ],
      },
      {
        type: "list",
        ordered: true,
        items: [[{ type: "paragraph", content: [text("One")] }]],
      },
      { type: "list", ordered: false, items: [[{ type: "paragraph", content: [text("Two")] }]] },
      { type: "code", language: "sh", code: "kubectl get pods\n" },
    ])
    expect(html).toMatch(/<h3[^>]*>Getting started<\/h3>/)
    expect(html).toMatch(/<strong[^>]*>Overview<\/strong>/)
    expect(html).toMatch(/<em>Logs<\/em><br\/>/)
    expect(html).toMatch(
      /<a href="https:\/\/ghost.org\/docs\/" target="_blank" rel="noreferrer noopener"/,
    )
    expect(html).toMatch(/<code[^>]*>kubectl<\/code>/)
    expect(html).toMatch(/<ol[^>]*><li[^>]*>.*One.*<\/li><\/ol>/)
    expect(html).toMatch(/<ul[^>]*><li[^>]*>.*Two.*<\/li><\/ul>/)
    expect(html).toMatch(/<pre[^>]*>kubectl get pods<\/pre>/)
  })

  test("shows markup in text as text", () => {
    const html = render([
      { type: "paragraph", content: [text('<img src=x onerror="alert(1)">')] },
      { type: "code", code: "<script>alert(1)</script>" },
    ])
    expect(html).not.toMatch(/<img|<script/)
    expect(html).toContain("&lt;img")
  })
})
