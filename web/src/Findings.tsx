import type { Problem } from "./api.ts";
import { texts } from "./texts.ts";

export function Findings({ problems }: { problems: Problem[] }) {
  if (problems.length === 0) {
    return null;
  }
  return (
    <>
      <h2>{texts.findings}</h2>
      <ul>
        {problems.map(({ at, message }) => (
          <li key={`${at} ${message}`}>
            <code>{at}</code>: {message}
          </li>
        ))}
      </ul>
    </>
  );
}
