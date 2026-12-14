import { useState } from "react";
import { type Finding, type Report, scanSite } from "../api.ts";
import { Failure } from "../Failure.tsx";
import { texts } from "../texts.ts";
import { messageOf } from "../useLoad.ts";

export function SecurityCheck({ name }: { name: string }) {
  const [report, setReport] = useState<Report>();
  const [failure, setFailure] = useState("");
  const [running, setRunning] = useState(false);

  const start = async () => {
    setRunning(true);
    setReport(undefined);
    setFailure("");
    try {
      setReport(await scanSite(name));
    } catch (error) {
      setFailure(messageOf(error));
    }
    setRunning(false);
  };

  return (
    <>
      <h1>
        {texts.securityCheck}: {name}
      </h1>
      <p>{texts.securityCheckHint}</p>
      <div className="buttons">
        <button type="button" disabled={running} onClick={start}>
          {running ? texts.checking : texts.startCheck}
        </button>
        <a href="#sites">{texts.back}</a>
      </div>
      {failure && <Failure text={failure} />}
      <section aria-live="polite" aria-label={texts.result}>
        {report && <Result report={report} />}
      </section>
    </>
  );
}

function Result({ report: { checked, skipped, findings } }: { report: Report }) {
  return (
    <>
      {checked.length > 0 && (
        <p>
          {texts.checkedHosts}: {checked.join(", ")}
        </p>
      )}
      {skipped.length > 0 && (
        <p>
          {texts.skippedHosts}: {skipped.join(", ")}
        </p>
      )}
      {findings.length === 0 && <p>{texts.nothingFound}</p>}
      <ul className="cards">
        {findings.map((finding) => (
          <li key={[finding.id, finding.host, finding.observed].join(" ")}>
            <Card finding={finding} />
          </li>
        ))}
      </ul>
    </>
  );
}

function Card({ finding }: { finding: Finding }) {
  const { id, severity, host, observed } = finding;
  const { summary, advice } = texts.weaknesses[id] ?? finding;
  return (
    <>
      <h2>{summary}</h2>
      <p className={severity === "important" ? "attention" : undefined}>
        {texts.severities[severity]}
      </p>
      <p>{advice}</p>
      <p className="hint">{[host, observed].filter(Boolean).join(" · ")}</p>
    </>
  );
}
