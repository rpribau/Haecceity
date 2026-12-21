// The Haecceity mark (UI-VISUAL §7.1, original to this repository): a rounded tile in `currentColor` (the accent, set
// by `.mark`) with a ring and a centre dot that take `fill`/`stroke` from CSS, so no colour sits in the markup.
export function Mark() {
  return (
    <span className="mark" aria-hidden="true">
      <svg viewBox="0 0 32 32" aria-hidden="true" focusable="false">
        <rect x="1" y="1" width="30" height="30" rx="9" fill="currentColor" stroke="none" />
        <circle cx="16" cy="16" r="7.25" fill="none" strokeWidth="2.5" />
        <circle cx="16" cy="16" r="2.75" stroke="none" />
      </svg>
    </span>
  );
}
