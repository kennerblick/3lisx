import { changes, compare, type Line } from "./diff.ts";
import { texts } from "./texts.ts";

const SIGNS = { same: " ", removed: "-", added: "+" };

/** The signs tell the difference without colours too. */
export function Comparison({ before, after }: { before: string; after: string }) {
  const groups = changes(compare(before, after));
  return (
    <section aria-label={texts.comparison}>
      {groups.length === 0 && <p>{texts.noDifference}</p>}
      {groups.map((lines, index) => (
        // The groups never change their order.
        // oxlint-disable-next-line react/no-array-index-key
        <pre key={index}>{lines.map(show)}</pre>
      ))}
    </section>
  );
}

function show({ kind, text }: Line, index: number) {
  return (
    <span key={index} className={kind}>
      {SIGNS[kind]} {text}
      {"\n"}
    </span>
  );
}
