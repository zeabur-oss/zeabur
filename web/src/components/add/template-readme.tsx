import type { ReadmeBlock, ReadmeInline } from "@/api/zeabur"
import { Command } from "@/components/bits"

/** A template's README, from the tree the server parsed. */
export function Readme({ blocks }: { blocks: ReadmeBlock[] }) {
  return (
    <div className="flex flex-col gap-3">
      {blocks.map((block, index) => (
        // oxlint-disable-next-line react/no-array-index-key -- blocks are positional
        <Block key={index} block={block} />
      ))}
    </div>
  )
}

function Block({ block }: { block: ReadmeBlock }) {
  switch (block.type) {
    case "heading":
      return block.level <= 2 ? (
        <h3 className="pt-2 type-heading text-main">
          <Inlines content={block.content} />
        </h3>
      ) : (
        <h4 className="pt-1 type-label text-main">
          <Inlines content={block.content} />
        </h4>
      )
    case "paragraph":
      return (
        <p className="type-body text-secondary">
          <Inlines content={block.content} />
        </p>
      )
    case "list": {
      const items = block.items.map((item, index) => (
        // oxlint-disable-next-line react/no-array-index-key -- items are positional
        <li key={index} className="pl-1 type-body text-secondary">
          <Readme blocks={item} />
        </li>
      ))
      return block.ordered ? (
        <ol className="flex list-decimal flex-col gap-2 pl-5">{items}</ol>
      ) : (
        <ul className="flex list-disc flex-col gap-2 pl-5">{items}</ul>
      )
    }
    case "code":
      return <Command text={block.code.trimEnd()} />
  }
}

function Inlines({ content }: { content: ReadmeInline[] }) {
  return content.map((inline, index) => (
    // oxlint-disable-next-line react/no-array-index-key -- inline runs are positional
    <Inline key={index} inline={inline} />
  ))
}

function Inline({ inline }: { inline: ReadmeInline }) {
  switch (inline.type) {
    case "text":
      return inline.text
    case "code":
      return (
        <code className="type-mono text-main" translate="no">
          {inline.code}
        </code>
      )
    case "emphasis":
      return (
        <em>
          <Inlines content={inline.content} />
        </em>
      )
    case "strong":
      return (
        <strong className="font-medium text-main">
          <Inlines content={inline.content} />
        </strong>
      )
    case "link":
      return (
        <a
          href={inline.href}
          target="_blank"
          rel="noreferrer noopener"
          className="text-main underline underline-offset-2 hover:text-foreground"
        >
          <Inlines content={inline.content} />
        </a>
      )
    case "lineBreak":
      return <br />
  }
}
