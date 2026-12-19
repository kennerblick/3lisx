import { getSites, type Site } from "../api.ts";
import { Loading } from "../Loading.tsx";
import { targetOf, titleOf } from "../sites/draft.ts";
import { texts } from "../texts.ts";
import { useLoad } from "../useLoad.ts";

export function Sites({ mayPrepare }: { mayPrepare: boolean }) {
  const { content, failure, reload } = useLoad(getSites);
  return (
    <>
      <div className="title">
        <h1>{texts.sites}</h1>
        {mayPrepare && (
          <a className="button" href="#new-site">
            {texts.newSite}
          </a>
        )}
      </div>
      {!content && <Loading failure={failure} reload={reload} />}
      {content?.length === 0 && <p>{texts.noSites}</p>}
      <ul className="cards">
        {content?.map((site) => (
          <li key={`${site.name} ${site.hosts.join()} ${site.listeners.join()}`}>
            <Card site={site} mayPrepare={mayPrepare} />
          </li>
        ))}
      </ul>
    </>
  );
}

function Card({ site, mayPrepare }: { site: Site; mayPrepare: boolean }) {
  return (
    <>
      <div className="title">
        <h2>{site.hosts.join(", ")}</h2>
        {mayPrepare && site.name && (
          <nav aria-label={site.name} className="buttons">
            <a href={`#check/${site.name}`} aria-label={`${texts.securityCheck}: ${site.name}`}>
              {texts.securityCheck}
            </a>
            <a href={`#site/${site.name}`} aria-label={`${texts.change}: ${site.name}`}>
              {texts.change}
            </a>
          </nav>
        )}
      </div>
      <p className="hint">
        {site.name ?? texts.withoutName} · {site.listeners.join(", ")}
      </p>
      <ul>
        {site.route.map((route) => {
          const { target, value } = targetOf(route);
          return (
            <li key={titleOf(route)}>
              <code>{titleOf(route)}</code> → {texts.targets[target]} <code>{value}</code>
            </li>
          );
        })}
      </ul>
    </>
  );
}
