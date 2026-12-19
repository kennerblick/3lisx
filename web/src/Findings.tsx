import type { Result } from "./api.ts";
import { texts } from "./texts.ts";

export function Findings({ result }: { result: Result }) {
  const { problems, files_checked } = result;
  return (
    <>
      {problems.length > 0 && <h2>{texts.findings}</h2>}
      <ul>
        {problems.map(({ at, message }) => (
          <li key={`${at} ${message}`}>
            <code>{at}</code>: {message}
          </li>
        ))}
      </ul>
      {!files_checked && <p className="hint">{texts.filesNotChecked}</p>}
    </>
  );
}
