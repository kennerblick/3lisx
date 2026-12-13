import { useCallback, useEffect, useState } from "react";
import { ApiError, type Status, getConfiguration, getStatus } from "../api.ts";
import { Failure } from "../Failure.tsx";
import { language, texts } from "../texts.ts";

interface State {
  status: Status;
  configuration: string;
}

const time = new Intl.DateTimeFormat(language, { dateStyle: "long", timeStyle: "medium" });

/** Does not refresh by itself, otherwise a forgotten window would keep the session alive. */
export function Overview() {
  const [state, setState] = useState<State>();
  const [failure, setFailure] = useState("");

  const load = useCallback(() => {
    Promise.all([getStatus(), getConfiguration()]).then(
      ([status, configuration]) => {
        setState({ status, configuration });
        setFailure("");
      },
      (error: unknown) => {
        setState(undefined);
        setFailure(error instanceof ApiError ? error.message : texts.unreachable);
      },
    );
  }, []);
  useEffect(load, [load]);

  return (
    <>
      <div className="title">
        <h1>{texts.overview}</h1>
        {state && (
          <button type="button" className="quiet" onClick={load}>
            {texts.refresh}
          </button>
        )}
      </div>
      {failure && <Failure text={failure} retry={load} />}
      {!state && !failure && <p>{texts.loading}</p>}
      {state && <Details {...state} />}
    </>
  );
}

function Details({ status, configuration }: State) {
  return (
    <>
      <dl>
        <dt>{texts.version}</dt>
        <dd>{status.version}</dd>
        <dt>{texts.started}</dt>
        <dd>{time.format(new Date(status.started))}</dd>
        <dt>{texts.activeConfiguration}</dt>
        <dd>
          <code title={status.configuration}>{status.configuration.slice(0, 12)}</code>
        </dd>
      </dl>
      <section aria-label={texts.activeConfiguration}>
        <h2>{texts.activeConfiguration}</h2>
        <pre>{configuration}</pre>
      </section>
    </>
  );
}
