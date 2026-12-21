// The reply of a slash command: markdown when the command says so, else plain text.
import { visible } from "../text/visible";
import { Lines } from "./Lines";
import { Markdown } from "./Markdown";

export function CommandReply({ name, format, text, isError }: { name: string; format: string; text: string; isError: boolean }) {
  return (
    <section className={`command-reply${isError ? " command-error" : ""}`} aria-label={`/${visible(name)} reply`}>
      <div className="command-name">
        /{visible(name)}
        {isError ? " (error)" : ""}
      </div>
      {format === "markdown" ? <Markdown text={text} /> : <Lines text={text} />}
    </section>
  );
}
