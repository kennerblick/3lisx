import { getVersions, type Version } from "../api.ts";
import { Loading } from "../Loading.tsx";
import { texts } from "../texts.ts";
import { showTime } from "../time.ts";
import { useLoad } from "../useLoad.ts";

/** The newest first. */
async function load(): Promise<Version[]> {
  return (await getVersions()).toReversed();
}

export function History() {
  const { content, failure, reload } = useLoad(load);
  return (
    <>
      <h1>{texts.history}</h1>
      {!content && <Loading failure={failure} reload={reload} />}
      {content?.length === 0 && <p>{texts.noVersions}</p>}
      {content && content.length > 0 && <Versions versions={content} />}
    </>
  );
}

function Versions({ versions }: { versions: Version[] }) {
  return (
    <div className="table">
      <table>
        <thead>
          <tr>
            <th>{texts.time}</th>
            <th>{texts.version}</th>
            <th>{texts.user}</th>
            <th>{texts.comment}</th>
          </tr>
        </thead>
        <tbody>
          {versions.map(({ time, version, user, comment }, index) => (
            // The same version can become active twice in a second.
            // oxlint-disable-next-line react/no-array-index-key
            <tr key={`${time} ${index}`}>
              <td>{showTime(time)}</td>
              <td>
                <a
                  href={`#version/${version}`}
                  aria-label={`${texts.show}: ${version.slice(0, 12)}`}
                >
                  <code>{version.slice(0, 12)}</code>
                </a>
              </td>
              <td>{user || texts.inFile}</td>
              <td>{comment}</td>
            </tr>
          ))}
        </tbody>
      </table>
    </div>
  );
}
