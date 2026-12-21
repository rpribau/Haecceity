// Settings › Permissions: the rules of `/permissions` data, each with the layer and file it came from (S1). Read
// only: the page never loosens what Haecceity asks (Design §5.3.5, S3 not proposed).
import { visible } from "../../text/visible";
import type { RuleRow } from "./data";
import { OriginChip } from "./Row";

const DOES = { allow: "Runs", ask: "Asks", deny: "Refused" } as const;

export function Rules({ rules, label }: { rules: RuleRow[]; label: string }) {
  if (!rules.length) return <p className="fine2">None: the mode decides.</p>;
  return (
    <table className="rules" aria-label={label}>
      <thead>
        <tr>
          <th scope="col">Tool</th>
          <th scope="col">Pattern</th>
          <th scope="col">Does</th>
          <th scope="col">From</th>
        </tr>
      </thead>
      <tbody>
        {rules.map((r, i) => (
          <tr key={i}>
            <td className="mono">{visible(r.rule.permission)}</td>
            <td className="mono">{visible(r.rule.pattern)}</td>
            <td className={`act-${r.rule.action}`}>{DOES[r.rule.action]}</td>
            <td>{r.origin ? <OriginChip origin={r.origin} path={r.path} /> : r.project ? <OriginChip origin="project" /> : null}</td>
          </tr>
        ))}
      </tbody>
    </table>
  );
}
