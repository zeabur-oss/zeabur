import { expect, test } from "bun:test"

import { pasted } from "@/model/pasted"

test.each([
  ["https://github.com/acme/web", "https://github.com/acme/web"],
  [" https://git.example.com/acme/web.git ", "https://git.example.com/acme/web.git"],
  ["git@github.com:acme/web.git", "git@github.com:acme/web.git"],
  ["ssh://git@git.example.com:2222/acme/web", "ssh://git@git.example.com:2222/acme/web"],
  ["github.com/acme/web", "https://github.com/acme/web"],
  ["git.example.com/acme/web.git", "https://git.example.com/acme/web.git"],
])("%s is a repository", (text, start) => {
  expect(pasted(text)).toEqual({ what: "git", start })
})

test.each([
  "nginx:1.29",
  "acme/web",
  "ghcr.io/acme/web:1.4",
  "localhost:5000/web",
  `acme/web@sha256:${"a".repeat(64)}`,
])("%s is an image", (text) => {
  expect(pasted(text)).toEqual({ what: "image", start: text })
})

test.each(["", "redis", "n8n", "open webui", "blog: ghost", "AI/ML"])("%s is words", (text) => {
  expect(pasted(text)).toBeUndefined()
})
