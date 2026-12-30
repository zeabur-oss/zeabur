// Reads the gzip tar that the web interface packs.

interface TarEntry {
  path: string
  /** `0`: a file; `2`: a symbolic link; `5`: a folder. */
  type: string
  mode: number
  modified: number
  link: string
  text: string
}

const text = new TextDecoder("utf-8", { ignoreBOM: true })

export async function readTar(blob: Blob): Promise<TarEntry[]> {
  const stream = blob.stream().pipeThrough(new DecompressionStream("gzip"))
  const raw = new Uint8Array(await new Response(stream).arrayBuffer())
  const out: TarEntry[] = []
  let pax = ""
  for (let at = 0; raw[at] !== 0;) {
    const field = (from: number, to: number) =>
      text.decode(raw.slice(at + from, at + to)).replace(/\0.*$/s, "")
    const size = parseInt(field(124, 136), 8)
    const body = text.decode(raw.slice(at + 512, at + 512 + size))
    const long = (key: string) => new RegExp(`\\d+ ${key}=(.*)\n`).exec(pax)?.[1]
    if (field(156, 157) === "x") pax = body
    else {
      out.push({
        path: long("path") ?? field(0, 100),
        type: field(156, 157),
        mode: parseInt(field(100, 108), 8),
        modified: parseInt(field(136, 148), 8),
        link: long("linkpath") ?? field(157, 257),
        text: body,
      })
      pax = ""
    }
    at += 512 + Math.ceil(size / 512) * 512
  }
  return out
}
