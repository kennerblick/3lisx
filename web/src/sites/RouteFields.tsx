import type { Login, Upstream } from "../api.ts";
import { Choice } from "../Choice.tsx";
import { Field } from "../Field.tsx";
import { texts } from "../texts.ts";
import { LimitFields } from "./LimitFields.tsx";
import { type DraftRoute, type Kind, PUBLIC, speaksFastcgi, type Target } from "./draft.ts";

interface Properties {
  route: DraftRoute;
  /** Empty if the site has none. */
  siteLogin: string;
  logins: Login[];
  upstreams: Upstream[];
  pathProblems: string[];
  endingProblems: string[];
  limitProblems: string[];
  valueProblems: string[];
  onChange: (route: DraftRoute) => void;
  onRemove?: () => void;
}

const KINDS: Kind[] = ["below", "exact", "ending"];
const TARGETS: Target[] = ["server", "upstream", "root", "redirect"];
const EXAMPLES = {
  server: "http://localhost:8080",
  root: "/srv/www",
  redirect: "https://example.com{uri}",
};

export function RouteFields(properties: Properties) {
  const { route, siteLogin, logins, upstreams, pathProblems, endingProblems, valueProblems } =
    properties;
  const { onChange, onRemove } = properties;
  const { path, kind, target, value } = route;
  const targets = TARGETS.filter((one) => one !== "upstream" || upstreams.length > 0);
  const setTarget = (next: string) => {
    const first = next === "upstream" ? (upstreams[0]?.name ?? "") : "";
    onChange({ ...route, target: next as Target, value: first });
  };
  const setValue = (next: string) => onChange({ ...route, value: next });
  return (
    <fieldset>
      <legend>{texts.route}</legend>
      <Field
        label={texts.path}
        value={path}
        onValue={(next) => onChange({ ...route, path: next })}
        problems={pathProblems}
      />
      <Choice
        label={texts.kind}
        value={kind}
        onValue={(next) => onChange({ ...route, kind: next as Kind })}
        options={KINDS.map((one) => [one, texts.kinds[one]])}
      />
      {kind === "ending" && (
        <Field
          label={texts.ending}
          placeholder=".php"
          value={route.ending}
          onValue={(ending) => onChange({ ...route, ending })}
          problems={endingProblems}
        />
      )}
      {logins.length > 0 && (
        <Choice
          label={texts.routeLogin}
          value={route.login === PUBLIC && !siteLogin ? "" : route.login}
          onValue={(login) => onChange({ ...route, login })}
          options={[
            ["", siteLogin ? texts.likeSite(siteLogin) : texts.openToEverybody],
            ...(siteLogin ? [[PUBLIC, texts.openToEverybody] as [string, string]] : []),
            ...logins.map(({ name }): [string, string] => [name, name]),
          ]}
        />
      )}
      <Choice
        label={texts.target}
        value={target}
        onValue={setTarget}
        options={targets.map((one) => [one, texts.targets[one]])}
      />
      {target === "upstream" ? (
        <Choice
          label={texts.values.upstream}
          value={value}
          onValue={setValue}
          problems={valueProblems}
          options={upstreams.map(({ name, servers }) => [name, `${name} (${servers.join(", ")})`])}
        />
      ) : (
        <Field
          label={texts.values[target]}
          placeholder={EXAMPLES[target]}
          problems={valueProblems}
          value={value}
          onValue={setValue}
        />
      )}
      {target === "root" && (
        <Field
          label={texts.index}
          placeholder="index.html"
          required={false}
          value={route.index}
          onValue={(index) => onChange({ ...route, index })}
        />
      )}
      {speaksFastcgi(route, upstreams) && (
        <Field
          label={texts.scriptRoot}
          placeholder="/var/www/html"
          value={route.scriptRoot}
          onValue={(scriptRoot) => onChange({ ...route, scriptRoot })}
        />
      )}
      <LimitFields
        label={texts.limitRoute}
        limit={route.limit}
        problems={properties.limitProblems}
        onChange={(limit) => onChange({ ...route, limit })}
      />
      {onRemove && (
        <button type="button" className="quiet" onClick={onRemove}>
          {texts.removeRoute}
        </button>
      )}
    </fieldset>
  );
}
