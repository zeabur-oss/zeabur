/** What applying a form does, before the person applies it. */
export function WhatHappens({ title, lines }: { title: string; lines: string[] }) {
  if (lines.length === 0) return null
  return (
    <section aria-label={title} className="flex flex-col gap-2">
      <span className="type-body font-medium text-main">{title}</span>
      <ul className="flex list-disc flex-col gap-2 pl-5 type-body text-main marker:text-tertiary">
        {lines.map((line) => (
          <li key={line}>{line}</li>
        ))}
      </ul>
    </section>
  )
}
