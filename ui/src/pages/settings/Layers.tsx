// Settings › Config files: the layers the loader read, lowest precedence first, with their paths, and its warnings
// (`/config` data `layers`, `warnings`).
import { visible } from "../../text/visible";
import type { ConfigData } from "./data";
import { OriginChip } from "./Row";

export function Layers({ config }: { config: ConfigData | null }) {
  if (!config) return null;
  return (
    <>
      <ol className="layers" aria-label="Config layers">
        <li>
          <span className="n">1</span>
          <OriginChip origin="default" />
          <span className="mono">built into Haecceity</span>
        </li>
        {config.layers.map((l, i) => (
          <li key={i}>
            <span className="n">{i + 2}</span>
            {l.code ? <OriginChip origin={l.code} path={l.path} /> : <span className="origin">{visible(l.origin)}</span>}
            <span className="mono">{l.path ? visible(l.path) : visible(l.origin)}</span>
          </li>
        ))}
      </ol>
      <h3 className="sub3">Warnings</h3>
      {config.warnings.length ? (
        config.warnings.map((w, i) => (
          <p key={i} className="swarn">
            {visible(w)}
          </p>
        ))
      ) : (
        <p className="fine2">None.</p>
      )}
      <p className="fine2">
        The same list in a terminal: <code>/config</code> in any chat, or <code>hae doctor</code>.
      </p>
    </>
  );
}
