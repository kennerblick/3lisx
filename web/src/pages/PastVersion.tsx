import { useCallback } from "react";
import { getConfiguration, getVersion } from "../api.ts";
import { Comparison } from "../Comparison.tsx";
import { Failure } from "../Failure.tsx";
import { Findings } from "../Findings.tsx";
import { Loading } from "../Loading.tsx";
import { Review } from "../Review.tsx";
import { texts } from "../texts.ts";
import { useLoad } from "../useLoad.ts";

/** Compares a version from the history with the active one, and returns to it. */
export function PastVersion({ id, mayActivate }: { id: string; mayActivate: boolean }) {
  const load = useCallback(async () => {
    const [active, version] = await Promise.all([getConfiguration(), getVersion(id)]);
    return { active, version };
  }, [id]);
  const { content, failure, reload } = useLoad(load);

  const show = ({ active, version }: Awaited<ReturnType<typeof load>>) => {
    const { configuration, valid } = version;
    if (mayActivate && valid && configuration !== active.text) {
      return (
        <Review
          before={active.text}
          edited={{ ...version, base: active.base }}
          next="history"
          mayActivate
          onBack={() => window.history.back()}
        />
      );
    }
    return (
      <>
        <Comparison before={active.text} after={configuration} />
        {!valid && <Failure text={texts.cannotActivate} />}
        <Findings result={version} />
      </>
    );
  };

  return (
    <>
      <h1>
        {texts.version} <code>{id.slice(0, 12)}</code>
      </h1>
      <p className="hint">{texts.compareWithActive}</p>
      {content ? show(content) : <Loading failure={failure} reload={reload} />}
    </>
  );
}
