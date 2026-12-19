import { getCertificates, getConfiguration, getStatus } from "../api.ts";
import { needsAttention } from "../certificates.ts";
import { Loading } from "../Loading.tsx";
import { texts } from "../texts.ts";
import { showTime } from "../time.ts";
import { useLoad } from "../useLoad.ts";

async function load() {
  const [status, configuration, certificates] = await Promise.all([
    getStatus(),
    getConfiguration(),
    getCertificates(),
  ]);
  return { status, configuration, needy: certificates.filter(needsAttention) };
}

/** Does not refresh by itself, otherwise a forgotten window would keep the session alive. */
export function Overview() {
  const { content, failure, reload } = useLoad(load);
  return (
    <>
      <div className="title">
        <h1>{texts.overview}</h1>
        {content && (
          <button type="button" className="quiet" onClick={reload}>
            {texts.refresh}
          </button>
        )}
      </div>
      {content ? <Details {...content} /> : <Loading failure={failure} reload={reload} />}
    </>
  );
}

function Details({ status, configuration, needy }: Awaited<ReturnType<typeof load>>) {
  return (
    <>
      {status.management_exposed && (
        <p className="failure" role="alert">
          {texts.managementExposed}
        </p>
      )}
      {needy.length > 0 && (
        <p className="failure" role="alert">
          {texts.needAttention}{" "}
          <a href="#certificates">{needy.map(({ name }) => name).join(", ")}</a>
        </p>
      )}
      <dl>
        <dt>{texts.version}</dt>
        <dd>{status.version}</dd>
        <dt>{texts.started}</dt>
        <dd>{showTime(status.started)}</dd>
        <dt>{texts.activeConfiguration}</dt>
        <dd>
          <code title={status.configuration}>{status.configuration.slice(0, 12)}</code>
        </dd>
      </dl>
      <section aria-label={texts.activeConfiguration}>
        <h2>{texts.activeConfiguration}</h2>
        <pre>{configuration.text}</pre>
      </section>
    </>
  );
}
