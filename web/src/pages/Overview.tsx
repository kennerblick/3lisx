import { getConfiguration, getStatus } from "../api.ts";
import { Loading } from "../Loading.tsx";
import { language, texts } from "../texts.ts";
import { useLoad } from "../useLoad.ts";

const time = new Intl.DateTimeFormat(language, { dateStyle: "long", timeStyle: "medium" });

async function load() {
  const [status, configuration] = await Promise.all([getStatus(), getConfiguration()]);
  return { status, configuration };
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

function Details({ status, configuration }: Awaited<ReturnType<typeof load>>) {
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
