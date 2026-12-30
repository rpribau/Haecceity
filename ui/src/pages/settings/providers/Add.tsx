// Add a provider (map-SETTINGS P5, the approved mock's `addProvider`): its name and address, then what it talks like and
// whether it needs a key; the third step is the host's confirmation. Nothing is sent before the second Next, which sends
// the whole entry as one change. The page never names a variable ([A5]): no key is `api_key_env: []`; otherwise the
// entry names none, and its key is saved from its screen, bound to this address.
import "./providers.css";
import { NewEntry } from "../entries";
import { useTyped } from "../code/entries";
import { TextField } from "../code/review";
import { arrows } from "../controls";
import { useProviders } from "../Providers";
import { closeSheet, openSheet, type SheetProps } from "../sheet";
import { NAME } from "../tools/servers";
import { BUILT_IN } from "./builtin";
import { openProvider } from "./Sheet";

export const openAddProvider = () => openSheet("providers", AddProvider);

const STEPS = ["Its name and address", "How it works", "Haecceity shows what changes"];
const KINDS = [
  ["openai_chat", "OpenAI"],
  ["anthropic_messages", "Anthropic"],
];
/** Plain http that leaves this computer: a key is never sent there. */
const PLAIN = /^http:\/\/(?!(localhost|127\.[\d.]+|\[::1\])([:/?#]|$))/i;

function AddProvider({ env }: SheetProps) {
  const { status } = useProviders();
  const [step, setStep] = useTyped("step", 1);
  const [name, setName] = useTyped("name", "");
  const [address, setAddress] = useTyped("address", "");
  const [dialect, setDialect] = useTyped("dialect", "openai_chat");
  const [key, setKey] = useTyped("key", true);
  const url = address.trim();
  const ask = () => {
    if (step === 1) {
      if (!NAME.test(name)) return "Give it a name of up to 32 letters, digits, - and _.";
      const taken = [...BUILT_IN, ...(status?.providers.map((p) => p.id) ?? [])];
      if (taken.some((id) => id.toLowerCase() === name.toLowerCase())) return "There is a provider with this name already.";
      if (!/^https?:\/\/[^/\s@]+(\/\S*)?$/i.test(url)) return "Type its address, starting with https:// or http://, with no user name or password.";
      setStep(2);
      return "";
    }
    if (key && PLAIN.test(url)) return "A key is never sent over plain http to another computer. Use an https address, or turn off It needs a key.";
    return { map: "providers", id: name, value: { base_url: url, ...(dialect === "openai_chat" ? {} : { dialect }), ...(key ? {} : { api_key_env: [] }) } };
  };
  return (
    <NewEntry section="providers" back="Providers and keys" onBack={closeSheet} title="Add a provider" ask={ask} onDone={() => openProvider(name)} env={env}>
      <ol className="st-steps">
        {STEPS.map((s, i) => (
          <li key={s} className={i + 1 === step ? "st-step-on" : ""} aria-current={i + 1 === step ? "step" : undefined}>
            {s}
          </li>
        ))}
      </ol>
      {step === 1 ? (
        <>
          <p className="lede">A service that runs models: a company's, a proxy, or a server on your network.</p>
          <TextField id="prov-name" label="Name" value={name} set={setName} placeholder="lab-proxy" />
          <TextField id="prov-address" label="Address" value={address} set={setAddress} placeholder="https://" />
          <p className="fine2">The address its documentation gives for an OpenAI-compatible or Anthropic service.</p>
        </>
      ) : (
        <>
          <div className="srow">
            <div className="sl">
              <b>Talks like</b>
              <p>Most services talk like OpenAI. Choose Anthropic only when its documentation says so.</p>
            </div>
            <div className="sc">
              <div className="seg st-seg" role="radiogroup" aria-label="Talks like">
                {KINDS.map(([v, word]) => (
                  <button key={v} type="button" role="radio" aria-checked={dialect === v} tabIndex={dialect === v ? 0 : -1} onKeyDown={arrows} onClick={() => setDialect(v!)}>
                    {word}
                  </button>
                ))}
              </div>
            </div>
          </div>
          <div className="srow">
            <div className="sl">
              <b>It needs a key</b>
              <p>A server on your own computer usually does not. You add the key on the next screen.</p>
            </div>
            <div className="sc">
              <button type="button" role="switch" className="switch" aria-checked={key} aria-label="It needs a key" onClick={() => setKey(!key)}>
                <span />
              </button>
            </div>
          </div>
          <p className="fine2">Chats can use it after Haecceity starts again.</p>
          <button type="button" className="btn btn-ghost btn-sm" onClick={() => setStep(1)}>
            Back to its name and address
          </button>
        </>
      )}
    </NewEntry>
  );
}
