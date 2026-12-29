// Attaching from the page (ATTACH-STEER-IMAGES.md §4, §5): every word a person reads about it (AT0's, as approved),
// what a file is by its first bytes, a picture made small enough to send, and the uploads, one after another. The
// page only routes and scales: what may be attached is judged by the engine, and its sentence is what is shown.
import { classify } from "../commands";
import type { Attached, AttachLimits } from "../gen";
import { sizeWords } from "../render/Picture";
import { attach, chipsOf, note, openPop, patchChip, setChips, type Chip, type Folder } from "../state/attach";
import { app, commandInTurn, errorText } from "../state/app";
import { slot } from "../state/store";
import { controller } from "../start";
import { visible } from "../text/visible";
import { inApp } from "../wire/app";
import { attachDrop, attachPut, blobGet } from "../wire/client";

export const MAC = typeof navigator !== "undefined" && /Mac|iPhone|iPad/.test(navigator.platform);
export const STEER_KEY = MAC ? "⌘↵" : "Ctrl+↵";

const many = (n: number, word: string) => `${n.toLocaleString("en-US")} ${word}${n === 1 ? "" : "s"}`;

export const SAY = {
  plus: "Attach or use a snippet",
  files: "from this project or your computer",
  folder: "with what Haecceity knows of it",
  images: "or paste or drop one here",
  url: "a web page, read when you send",
  find: "Find a file or folder in this project",
  findFolder: "Find a folder, or type a path such as ~/notes",
  none: "Nothing here by that name",
  looking: "Looking…",
  computer: "From your computer…",
  outsideFolder: "outside the project: a list only, and it asks first",
  outsideFile: "outside the project: it asks first",
  drop: "Drop to attach",
  droppedFolder: (name: string) => `${inApp ? "The window" : "A browser"} does not say where a dropped folder is, so “${name}” was not attached.`,
  findDropped: (name: string) => `Find “${name}” in this project`,
  attachPage: "Attach this page",
  offerWhy: "so the agent reads it, not only its address",
  blind: (model: string) => `${model} cannot see pictures: it gets their names, not what is in them.`,
  changeModel: "Change model",
  scaled: "made smaller to send",
  known: (n: number) => `${many(n, "file")} · in the map`,
  reading: (n: number) => `${many(n, "file")} · still being read`,
  listed: "a list only",
  most: (n: number) => `One message carries at most ${n} things. Remove one to add another.`,
  refused: (name: string, why: string) => `${name} was not attached: ${why}`,
  textTooLarge: (size: string) =>
    `it is ${size}, and 50 KB of text is the most a file from your computer can be. If it is in the project, attach it with + › Files: the agent reads it in parts.`,
  pictureTooLarge: (size: string) => `it is ${size}, and a picture from your computer can be at most 3 MB. Save it smaller and attach it again.`,
  pdf: "PDF files cannot be attached yet. Paste the part that matters.",
  kind: "only text files and PNG, JPEG, GIF or WebP pictures can be.",
  unread: inApp ? "it could not be read here." : "this browser could not read it.",
  failed: "did not arrive",
  gone: inApp ? "not kept when the engine stopped" : "not kept when hae serve stopped",
  again: "attach it again",
  onItsWay: "What you attached is still on its way",
  attachAgain: "Attach it again, or remove it",
  notAddress: "That is not a web address. One looks like https://example.org/page.",
  privateHost: (host: string) => `${host} is a private or local address. Haecceity does not fetch those.`,
  pagePicture: "That address is a picture. Save it and attach the file.",
  webOff: "The web is off in this chat, so this page cannot be read. You can still write its address in the message.",
  resAsking: (server: string) => `Asking the server ${server} for its files…`,
  resEmpty: (server: string) => `The server ${server} has no files to give.`,
  resFailed: (server: string) => `The server ${server} did not give its list. Type on to ask again.`,
  resNone: (server: string) => `The server ${server} has none by that name.`,
  resMany: (shown: number, of: number) => `The first ${shown.toLocaleString("en-US")} of ${of.toLocaleString("en-US")}. Type part of the name to find the rest`,
  resKind: "only text and pictures are read from a server",
  queue: "Queue",
  queueTitle: "Send after this turn (Enter)",
  steer: "Steer",
  steerTitle: `Stop what is running and follow this now (${MAC ? "⌘" : "Ctrl"}+Enter)`,
} as const;

/** The server a reference names (`mcp:<server>:<address>`, 0.3.2 MP2); null for a page. */
export const serverOf = (ref: string, from: string): string | null => (from === "url" && /^mcp:([^:]+):/.exec(ref)?.[1]) || null;

/** What stands after a chip's name. */
export function secondWord(c: Chip): string {
  if (c.state === "up") return "…";
  if (c.state !== "ready") return c.old ? "" : SAY[c.state];
  const server = serverOf(c.ref, c.from);
  if (server !== null) return [c.bytes === undefined ? "" : sizeWords(c.bytes), `from ${visible(server)}`].filter(Boolean).join(" · ");
  if (c.kind === "url") return "read when you send";
  if (c.folder) return c.folder.state === "listed" ? SAY.listed : SAY[c.folder.state](c.folder.files ?? 0);
  if (c.scaled) return SAY.scaled;
  if (c.picture?.width) return `${c.picture.width.toLocaleString("en-US")} × ${c.picture.height.toLocaleString("en-US")}`;
  const most = app.getState().attach?.max_text_bytes ?? Infinity;
  if (c.kind === "file" && (c.bytes ?? 0) > most) return `first ${Math.round(most / 1024)} KB of ${sizeWords(c.bytes!)}`;
  return c.bytes === undefined ? "" : sizeWords(c.bytes);
}

/** Why the message cannot go now; null when it can. */
export const held = (chips: Chip[]): string | null =>
  chips.some((c) => c.state === "up") ? SAY.onItsWay : chips.some((c) => c.state !== "ready") ? SAY.attachAgain : null;

// ── Adding and removing ──
let serial = 0;
const newKey = () => `${Date.now().toString(36)}-${++serial}`;

/** Adds a chip to a chat unless the message is full, and says so. The chip's key. */
export function addChip(session: string, c: Omit<Chip, "key">): string | null {
  const most = app.getState().attach?.max_attachments ?? 0;
  const chips = chipsOf(session);
  const same = chips.find((x) => x.from !== "upload" && x.from === c.from && x.ref === c.ref);
  if (same) return same.key;
  if (chips.length >= most) {
    note({ text: SAY.most(most) });
    return null;
  }
  const key = newKey();
  setChips(session, (list) => list.concat({ ...c, key }));
  return key;
}

export function removeChip(session: string, c: Chip): void {
  setChips(session, (chips) => chips.filter((x) => x.key !== c.key));
  const full = SAY.most(app.getState().attach?.max_attachments ?? 0);
  attach.setState((s) => ({
    ...s,
    notes: s.notes.filter((n) => n.text !== full),
    pop: s.pop?.kind === "card" && s.pop.chip === c.key ? null : s.pop,
  }));
  if (c.from === "upload" && c.ref && c.slot) dropUpload(c.slot, c.ref);
}
/** The host lets go of the bytes; one it no longer has is no matter. */
const dropUpload = (slotId: string, id: string) => void (controller?.client && attachDrop(controller.client, { slot: slotId, id }).catch(() => {}));

const isPicture = (path: string) => /\.(png|jpe?g|gif|webp)$/i.test(path);
export const baseName = (path: string) => path.replace(/\/+$/, "").split("/").pop() || path;

export function addFile(path: string, bytes?: number): string | null {
  return addChip(slot.getState().sessionId, { kind: isPicture(path) ? "image" : "file", name: path, from: "path", ref: path, state: "ready", bytes });
}

/** A folder: its chip at once, then what the agent starts with, asked again while the map still reads it. */
export function addFolder(path: string, files?: number, outside = false): string | null {
  const session = slot.getState().sessionId;
  const key = addChip(session, { kind: "folder", name: path.replace(/\/*$/, "/"), from: "path", ref: path, state: "ready", folder: { state: outside ? "listed" : files === undefined ? "reading" : "known", files } });
  if (key) void readFolder(session, key, path);
  return key;
}

const FOLDER_AGAIN_MS = 1500;
export async function readFolder(session: string, key: string, path: string): Promise<void> {
  const here = () => slot.getState().sessionId === session && chipsOf(session).some((c) => c.key === key);
  while (controller && here()) {
    let data: (Folder & { refused?: string }) | null | undefined;
    try {
      data = (await commandInTurn(controller, "attach", `folder ${path} --json`)).data as typeof data;
    } catch {
      return; // the chip stays: the engine reads the folder again when the message goes
    }
    if (!data || !here()) return;
    if (data.refused) {
      setChips(session, (chips) => chips.filter((c) => c.key !== key));
      return note({ text: SAY.refused(visible(path), visible(data.refused)) });
    }
    patchChip(session, key, { folder: { state: data.state, files: data.files, card: data.card ?? {} } });
    if (data.state !== "reading") return;
    await new Promise((r) => setTimeout(r, FOLDER_AGAIN_MS));
  }
}

function hostOf(url: string): string | null {
  try {
    const u = new URL(url);
    return /^https?:$/.test(u.protocol) && (u.hostname.includes(".") || u.hostname === "localhost" || u.hostname.startsWith("[")) ? u.hostname : null;
  } catch {
    return null;
  }
}
const PRIVATE = /^(localhost$|127\.|10\.|192\.168\.|169\.254\.|172\.(1[6-9]|2\d|3[01])\.|\[|0\.)|\.(local|internal|localhost|lan)$/;

/** Attach the page at `address`: null, or why not. What may be fetched is the engine's to say when the message goes. */
export async function addPage(address: string): Promise<string | null> {
  const url = address.trim();
  const host = hostOf(url);
  if (!host) return SAY.notAddress;
  if (PRIVATE.test(host)) return SAY.privateHost(host);
  if (isPicture(new URL(url).pathname)) return SAY.pagePicture;
  const session = slot.getState().sessionId;
  // Not waited for long: beside a turn the answer may come late, and the engine says it again when the message goes.
  const web = controller && (await Promise.race([commandInTurn(controller, "web").catch(() => null), new Promise<null>((r) => setTimeout(r, 2000, null))]));
  if ((web?.data as { enabled?: unknown } | null | undefined)?.enabled === false) return SAY.webOff;
  addChip(session, { kind: "url", name: host, from: "url", ref: url, state: "ready" });
  return null;
}

// ── A server's resources (V0.3.2-PART-B.md §5.3) ──
/** One row of `/mcp resources`: the server's text, escaped and cut by the engine. */
export interface ServerResource {
  uri: string;
  name: string;
  bytes?: number;
  kind: "text" | "image" | "other";
}
export interface ResourcesFound {
  state: "loading" | "ready" | "failed";
  total: number;
  matches: number;
  resources: ServerResource[];
}

/** `@server:` and what is typed after it, at the end of the draft; `at` is where it starts. */
export function typedResource(draft: string): { server: string; filter: string; at: number } | null {
  const m = /(^|\s)@([A-Za-z0-9_-]+):([^\n]*)$/.exec(draft);
  return m && { server: m[2]!, filter: m[3]!.trim(), at: m.index + m[1]!.length };
}

/** What the engine knows of the server's resources; it answers from its last list, beside a turn too. */
export async function askResources(server: string, filter: string): Promise<ResourcesFound> {
  const none: ResourcesFound = { state: "failed", total: 0, matches: 0, resources: [] };
  try {
    const reply = controller && (await commandInTurn(controller, "mcp", `resources ${server} ${filter}`.trim()));
    return (reply && !reply.is_error && (reply.data as unknown as ResourcesFound | null)) || none;
  } catch {
    return none;
  }
}

/** Attach a chosen one: read by its server when the message goes. What the server says is neither text nor a picture is
 * refused now; the engine judges the rest by their bytes. */
export function addResource(server: string, r: ServerResource): void {
  if (r.kind === "other") return note({ text: SAY.refused(visible(r.name), SAY.resKind) });
  addChip(slot.getState().sessionId, { kind: r.kind === "image" ? "image" : "file", name: r.name, from: "url", ref: `mcp:${server}:${r.uri}`, state: "ready", bytes: r.bytes });
}

// ── Files of the person's computer: read in this tab, judged by the engine ──
/** The bytes of a file as base64. */
function base64(blob: Blob): Promise<string> {
  return new Promise((resolve, reject) => {
    const r = new FileReader();
    r.onload = () => resolve(String(r.result).split(",")[1] ?? "");
    r.onerror = () => reject(r.error);
    r.readAsDataURL(blob);
  });
}

/** What the first bytes say: a picture kind, `pdf`, `binary`, or `text`. Only to choose what the page does with it. */
export function sniff(head: string): string {
  if (head.startsWith("\x89PNG\r\n\x1a\n")) return "image/png";
  if (head.startsWith("\xff\xd8\xff")) return "image/jpeg";
  if (/^GIF8[79]a/.test(head)) return "image/gif";
  if (head.startsWith("RIFF") && head.slice(8, 12) === "WEBP") return "image/webp";
  if (head.startsWith("%PDF-")) return "pdf";
  return head.includes("\0") ? "binary" : "text";
}

/** The picture as it is, or drawn smaller until it fits; null when it cannot be made to fit. Drawing it again leaves
 * its metadata behind, and of a moving picture its first frame only. */
export async function fitPicture(file: Blob, kind: string, limits: AttachLimits): Promise<{ blob: Blob; scaled: boolean } | null> {
  const small = file.size <= limits.max_upload_bytes;
  let bitmap: ImageBitmap;
  try {
    bitmap = await createImageBitmap(file);
  } catch {
    // This browser cannot draw it: the engine says what it is.
    return small ? { blob: file, scaled: false } : null;
  }
  try {
    const long = Math.max(bitmap.width, bitmap.height);
    if (small && long <= limits.picture_side) return { blob: file, scaled: false };
    const canvas = document.createElement("canvas");
    for (let k = Math.min(1, limits.picture_side / long); k * long >= 64; k *= 0.75) {
      canvas.width = Math.max(1, Math.round(bitmap.width * k));
      canvas.height = Math.max(1, Math.round(bitmap.height * k));
      canvas.getContext("2d")!.drawImage(bitmap, 0, 0, canvas.width, canvas.height);
      const blob = await new Promise<Blob | null>((done) => canvas.toBlob(done, kind, 0.9));
      if (blob && blob.size <= limits.max_upload_bytes) return { blob, scaled: true };
    }
    return null;
  } finally {
    bitmap.close();
  }
}

/** One upload at a time: a picture is up to 4 MB on the one connection the chat streams over. */
let line: Promise<void> = Promise.resolve();

/** Files pasted, dropped or picked: a chip each at once, then their bytes go to the host. */
export async function attachFiles(files: File[]): Promise<void> {
  if (!files.length || !app.getState().attach) return;
  // While the chat changes, the chat on screen is one this tab has left (T86-002).
  await controller?.settled();
  const session = slot.getState().sessionId;
  for (const file of files) {
    const name = file.name || "pasted";
    const key = addChip(session, { kind: file.type.startsWith("image/") ? "image" : "file", name, from: "upload", ref: "", state: "up", bytes: file.size });
    if (!key) return;
    line = line.then(() => prepare(session, key, name, file));
  }
  return line;
}

async function prepare(session: string, key: string, name: string, file: File): Promise<void> {
  const limits = app.getState().attach;
  const refuse = (why: string) => {
    setChips(session, (chips) => chips.filter((c) => c.key !== key));
    note({ text: SAY.refused(visible(name), why) });
  };
  if (!limits) return;
  try {
    const kind = sniff(atob(await base64(file.slice(0, 8192))));
    let blob: Blob = file;
    let scaled = false;
    if (kind === "pdf") return refuse(SAY.pdf);
    if (kind.startsWith("image/")) {
      const fit = await fitPicture(file, kind, limits);
      if (!fit) return refuse(SAY.pictureTooLarge(sizeWords(file.size)));
      ({ blob, scaled } = fit);
    } else if (file.size > limits.max_text_bytes) return refuse(kind === "text" ? SAY.textTooLarge(sizeWords(file.size)) : SAY.kind);
    patchChip(session, key, { data: await base64(blob), scaled });
  } catch {
    return refuse(SAY.unread);
  }
  await put(session, key);
}

/** Sends a chip's bytes to the host, which answers what it is or why it is not taken. */
async function put(session: string, key: string): Promise<void> {
  const c = chipsOf(session).find((x) => x.key === key);
  if (!c?.data) return; // removed while it was read
  const s = slot.getState();
  try {
    if (!controller?.client || s.sessionId !== session) throw new Error("the chat is not open");
    const { id, attached } = await attachPut(controller.client, { slot: s.slot, name: c.name, data: c.data });
    if (!id) {
      setChips(session, (chips) => chips.filter((x) => x.key !== key));
      return note({ text: SAY.refused(visible(c.name), visible(attached.refused ?? SAY.kind)) });
    }
    if (!chipsOf(session).some((x) => x.key === key)) return dropUpload(s.slot, id); // removed on its way
    patchChip(session, key, arrived(c, s.slot, id, attached));
  } catch (error) {
    patchChip(session, key, { state: "failed" });
    if (controller?.client) note({ text: SAY.refused(visible(c.name), `${errorText(error)}.`) });
  }
}
const arrived = (c: Chip, slotId: string, id: string, a: Attached): Partial<Chip> => ({
  state: "ready",
  slot: slotId,
  ref: id,
  name: a.name || c.name,
  kind: a.kind === "image" ? "image" : "file",
  bytes: a.bytes,
  picture: a.picture ?? undefined,
});

/** "attach it again": its bytes when this tab still has them; else false, and the person picks the file. */
export function attachAgain(session: string, c: Chip): boolean {
  if (!c.data) return false;
  patchChip(session, c.key, { state: "up" });
  line = line.then(() => put(session, c.key));
  return true;
}

/** What an earlier message carried, back as chips (REWIND.md §7): what the project or the web still has by its name, a
 * picture by its bytes, which the chat keeps; a text file of the person's computer is nowhere, so it is attached again. */
export function bringBack(session: string, list: Attached[]): void {
  for (const a of list) {
    if (a.refused) continue;
    if (a.url) addChip(session, { kind: a.kind, name: a.name, from: "url", ref: a.url, state: "ready", bytes: a.bytes });
    else if (a.path && a.kind === "folder") addFolder(a.path);
    else if (a.path) addFile(a.path, a.bytes);
    else {
      const { picture } = a;
      const key = addChip(session, { kind: a.kind, name: a.name, from: "upload", ref: "", state: picture ? "up" : "gone", old: true, bytes: a.bytes });
      if (key && picture) line = line.then(() => pictureBack(session, key, picture.sha256));
    }
  }
}
async function pictureBack(session: string, key: string, sha256: string): Promise<void> {
  try {
    const { data } = await blobGet(controller!.client!, { slot: slot.getState().slot, sha256 });
    patchChip(session, key, { data });
  } catch {
    return patchChip(session, key, { state: "gone" });
  }
  await put(session, key);
}

// ── What a paste or a drop holds ──
/** The files of a paste. An office program puts a picture of the copied text beside it: then the text is meant. */
export function pastedFiles(data: DataTransfer): File[] {
  const files = [...data.files];
  const text = data.getData("text/plain").trim();
  return text && !files.some((f) => text.includes(f.name)) ? [] : files;
}

/** The one web address a paste holds, else null. */
export const pastedAddress = (text: string): string | null => (/^https?:\/\/\S+$/.test(text.trim()) && hostOf(text.trim()) ? text.trim() : null);

/** A drop: its files are attached; a folder gives only its name (R15), so the page offers to find it. */
export function dropped(data: DataTransfer): void {
  const entries = [...data.items].filter((i) => i.kind === "file").map((i) => i.webkitGetAsEntry?.() ?? null);
  const files = [...data.files];
  void attachFiles(files.filter((_, i) => !entries[i]?.isDirectory));
  files.forEach((f, i) => {
    if (!entries[i]?.isDirectory) return;
    const name = visible(f.name);
    note({ text: SAY.droppedFolder(name), act: { word: SAY.findDropped(name), run: () => openPop({ kind: "find", only: "folder", q: f.name }) } });
  });
}

/** Whether a typed line, sent now, takes the chips with it: the web page's own and the engine's commands do not. */
export function carries(line: string): boolean {
  const a = classify(line, app.getState().commands);
  return a.kind === "prompt" || a.kind === "empty" || (a.kind === "op" && a.op.type === "run_command");
}
