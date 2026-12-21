// The turn's Steps line (UI-DESIGN-2 §6.6): "2 of 4 · Run clippy with warnings denied", opening in place to the list.
// Each step's state is a glyph and a word.
import type { Todo } from "../gen";
import { Icon, type IconName } from "../icons/Icon";
import { visible } from "../text/visible";
import { stepsWords } from "./turns";

const MARK: Record<Todo["status"], [IconName, string]> = {
  pending: ["circle-dashed", "to do"],
  in_progress: ["chevron-right", "in progress"],
  completed: ["check", "done"],
  cancelled: ["x", "cancelled"],
};

export function Todos({ todos }: { todos: Todo[] }) {
  return (
    <details className="turn-steps">
      <summary className="act">
        <Icon name="chevron-right" className="icon-sm chev" />
        <span className="verb">Steps</span>
        <span className="obj">{visible(stepsWords(todos))}</span>
      </summary>
      <ul className="sub">
        {todos.map((t, i) => (
          <li key={i} className={`step step-${t.status}`}>
            <Icon name={MARK[t.status][0]} className="icon-sm" />
            <span>{visible(t.content)}</span> <span className="visually-hidden">({MARK[t.status][1]})</span>
          </li>
        ))}
      </ul>
    </details>
  );
}
