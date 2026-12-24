import { describe, expect, test } from "bun:test"

import {
  choicesOf,
  inputProblem,
  itemsOf,
  textOf,
  textOfLines,
  valueOf,
  type TemplateInput,
} from "@/model/inputs"

const list: TemplateInput = {
  name: "watch",
  description: "",
  required: true,
  schema: { type: "array", items: { type: "string", format: "namespace" } },
}

describe("the text of an input's value", () => {
  test("reads back as the value it stands for", () => {
    for (const [type, value] of [
      ["boolean", false],
      ["integer", 3],
      ["string", "3"],
      ["array", ["a", "b"]],
    ] as const)
      expect(valueOf({ type }, textOf(value))).toEqual(value)
  })

  test("of an integer may have zeros in front", () => {
    expect(valueOf({ type: "integer" }, "02")).toBe(2)
  })

  test("of the wrong type stays a text for the server to refuse", () => {
    expect(valueOf({ type: "integer" }, "three")).toBe("three")
  })

  test("a list gives its items, and another text is refused", () => {
    expect(itemsOf('["a","b"]')).toEqual(["a", "b"])
    expect(itemsOf("")).toEqual([])
    expect(inputProblem(list, '["a"]')).toBeUndefined()
    expect(inputProblem(list, "a")).toBe("invalid")
    expect(inputProblem(list, "")).toBe("empty")
  })

  test("of lines is a list without the empty ones", () => {
    expect(textOfLines(" a \n\nb\n")).toBe('["a","b"]')
    expect(textOfLines("\n")).toBe("[]")
  })
})

describe("the choices of a component's input", () => {
  const retention: TemplateInput = {
    name: "retention",
    description: "",
    required: false,
    schema: { type: "string" },
  }

  test("keep the value that holds, also when it is none of the common ones", () => {
    expect(choicesOf(retention, "14d")).not.toContain("45d")
    expect(choicesOf(retention, "45d")).toContain("45d")
  })

  test("are none for an input that nothing is known about", () => {
    expect(choicesOf({ ...retention, name: "endpoint" }, "x")).toBeUndefined()
  })
})
