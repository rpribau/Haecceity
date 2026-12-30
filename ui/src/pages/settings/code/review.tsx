// What the code helpers' files share: the way to Review, and a typed field of a new entry's form.
import { openPage } from "../../../state/dialogs";
import { trustView } from "../../../state/trust";
import { visible } from "../../../text/visible";

export const review = (key: string) => {
  trustView.setState((v) => ({ ...v, open: key }));
  openPage("review");
};

export const ReviewButton = ({ name, to }: { name: string; to: string }) => (
  <button type="button" className="btn btn-secondary btn-sm" aria-label={`Review ${visible(name)}`} onClick={() => review(to)}>
    Review
  </button>
);

export const TextField = ({ id, label, value, set, placeholder }: { id: string; label: string; value: string; set: (v: string) => void; placeholder: string }) => (
  <div className="st-field">
    <label htmlFor={id}>{label}</label>
    <input id={id} className="field st-text mono" value={value} placeholder={placeholder} spellCheck={false} autoComplete="off" onChange={(e) => set(e.target.value)} />
  </div>
);
