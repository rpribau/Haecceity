// AT5c: real picture bytes made here (no binary file in the repository), and a past chat that shows them.
import { createHash } from "node:crypto";
import { crc32, deflateSync } from "node:zlib";
import type { Attached, Message, Picture } from "../src/gen";

type Rgb = [number, number, number];

/** A PNG of `width` x `height`: bands, so it reads as a screen and a wrong shape is seen. */
export function png(width: number, height: number, paper: Rgb = [244, 241, 234], ink: Rgb = [60, 72, 88]): Buffer {
  const chunk = (type: string, data: Buffer) => {
    const body = Buffer.concat([Buffer.from(type, "latin1"), data]);
    const out = Buffer.alloc(body.length + 8);
    out.writeUInt32BE(data.length, 0);
    body.copy(out, 4);
    out.writeUInt32BE(crc32(body), body.length + 4);
    return out;
  };
  const head = Buffer.alloc(13);
  head.writeUInt32BE(width, 0);
  head.writeUInt32BE(height, 4);
  head.set([8, 2, 0, 0, 0], 8);
  const rows = Buffer.alloc(height * (1 + width * 3));
  for (let y = 0; y < height; y++)
    for (let x = 0; x < width; x++) {
      const on = y < 48 || (y % 56 > 30 && y % 56 < 42 && x > 24 && x < width * (0.4 + ((y / 56) | 0) * 0.13 % 0.5));
      rows.set(on ? ink : paper, y * (1 + width * 3) + 1 + x * 3);
    }
  return Buffer.concat([Buffer.from("\x89PNG\r\n\x1a\n", "latin1"), chunk("IHDR", head), chunk("IDAT", deflateSync(rows)), chunk("IEND", Buffer.alloc(0))]);
}

export const blobs: Record<string, { media_type: string; data: string }> = {};
function kept(width: number, height: number, paper?: Rgb): Picture {
  const bytes = png(width, height, paper);
  const sha256 = createHash("sha256").update(bytes).digest("hex");
  blobs[sha256] = { media_type: "image/png", data: bytes.toString("base64") };
  return { media_type: "image/png", width, height, bytes: bytes.length, sha256 };
}

const phone = kept(390, 844);
const page = kept(1280, 720, [232, 238, 244]);
const dark = kept(390, 700, [40, 44, 52]);
const gone: Picture = { ...phone, sha256: "f".repeat(64) };

let n = 0;
export function read(picture: Picture, path: string): Message[] {
  const id = `p${++n}`;
  return [
    { role: "assistant", content: null, tool_calls: [{ id, name: "read", arguments: JSON.stringify({ filePath: path }) }] },
    { role: "tool", tool_call_id: id, content: "<type>image</type>", metadata: { title: path, image: picture } },
  ];
}

const attachments: Attached[] = [
  { kind: "file", name: "retry.md", path: "docs/retry.md", bytes: 4120 },
  { kind: "image", name: "before.png", bytes: page.bytes, picture: page },
  { kind: "url", name: "Retry, explained", url: "https://example.org/retry" },
  { kind: "file", name: "plan.pdf", refused: "PDF files cannot be attached yet." },
];

/** What a person sent with pictures, one read alone, a run of reads, and one whose file is gone. */
export const pictureHistory: Message[] = [
  { role: "user", content: "The header covers the title on a phone. Fix it.", attachments },
  { role: "assistant", content: "I'll look at the page at 390 px first." },
  ...read(phone, "shots/after-390.png"),
  { role: "assistant", content: "The title is clear now. Here are the other sizes." },
  ...read(page, "shots/after-1280.png"),
  ...read(dark, "shots/dark-390.png"),
  ...read(gone, "shots/old.png"),
  { role: "assistant", content: "All three sizes read well." },
];
