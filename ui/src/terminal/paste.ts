// What a paste may carry into a terminal (TERMINAL-PANE.md §6.4, R8), and typed text cut for the wire.

/** Pasted text without its control characters, tab and line ends kept: an escape in it could end the bracketed paste
 * and run the rest. */
export const clean = (text: string): string => text.replace(/[\u0000-\u0008\u000b\u000c\u000e-\u001f\u007f-\u009f]/g, "");

const decoder = new TextDecoder();

/** The start of `text` in at most `max` bytes of UTF-8, never half a character (a lone surrogate becomes U+FFFD). */
export function head(text: string, max: number): string {
  const bytes = new TextEncoder().encode(text.slice(0, max));
  let end = Math.min(max, bytes.length);
  while (end < bytes.length && end > 0 && (bytes[end]! & 0xc0) === 0x80) end--;
  return decoder.decode(bytes.subarray(0, end));
}
