// A program and its arguments, one field each, never a command line to split (§3 N3). Add a server and a language
// server's program use it.
export function ProgramFields({ id, label, program, setProgram, args, setArgs, disabled }: { id: string; label: string; program: string; setProgram: (v: string) => void; args: string[]; setArgs: (v: string[]) => void; disabled?: boolean }) {
  return (
    <>
      <div className="st-field">
        <label htmlFor={id}>{label}</label>
        <input id={id} className="field st-text mono" value={program} placeholder="for example: npx" spellCheck={false} autoComplete="off" aria-describedby={`${id}-hint`} disabled={disabled} onChange={(e) => setProgram(e.target.value)} />
        <span className="fine2" id={`${id}-hint`}>
          The program's name, or where it is.
        </span>
      </div>
      <fieldset className="st-field st-args">
        <legend>Its arguments, one per field</legend>
        {args.map((a, i) => (
          <span key={i} className="st-add">
            <input className="field mono st-text" value={a} spellCheck={false} autoComplete="off" aria-label={`Argument ${i + 1}`} disabled={disabled} onChange={(e) => setArgs(args.map((x, j) => (j === i ? e.target.value : x)))} />
            <button type="button" className="btn btn-ghost btn-sm" aria-label={`Remove argument ${i + 1}`} disabled={disabled} onClick={() => setArgs(args.filter((_, j) => j !== i))}>
              Remove
            </button>
          </span>
        ))}
        <button type="button" className="btn btn-secondary btn-sm st-self" disabled={disabled} onClick={() => setArgs([...args, ""])}>
          Add an argument
        </button>
      </fieldset>
    </>
  );
}
