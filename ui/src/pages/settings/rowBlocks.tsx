// What the rows of a few sections draw that is not one value (F12): the names of what a file holds, the rules in force,
// what was loaded. A section's row names one as its `control` (at the right) or `below` (under the row).
import { visible } from "../../text/visible";
import { app } from "../../state/app";
import { useStore } from "../../state/store";
import { settingsData } from "./data";
import { Rules } from "./Permissions";

const Names = ({ names }: { names: string[] }) => <span className="sval">{visible(names.join(", ") || "None")}</span>;

/** The names under a prefix of `/config`'s settings (`command.`). */
function useNames(prefix: string): string[] {
  const config = useStore(settingsData, (s) => s.config);
  return (config?.settings ?? []).filter((x) => x.key.startsWith(prefix)).map((x) => x.key.slice(prefix.length));
}

export function ModelNames() {
  return <Names names={useNames("models.")} />;
}

export function AgentNames() {
  const agents = useStore(app, (s) => s.agents);
  const named = useNames("agent.");
  return <Names names={agents.length ? agents.map((a) => a.name) : named} />;
}

export function CommandNames() {
  return <Names names={useNames("command.")} />;
}

export function RulesInForce() {
  const p = useStore(settingsData, (s) => s.permissions);
  if (!p) return null;
  return (
    <>
      <Rules rules={p.rules} label="Your rules" />
      {p.agentRules.length > 0 && (
        <>
          <h3 className="sub3">Rules of the agent {visible(p.agent ?? "")}</h3>
          <Rules rules={p.agentRules} label={`Rules of the agent ${p.agent ?? ""}`} />
        </>
      )}
    </>
  );
}
