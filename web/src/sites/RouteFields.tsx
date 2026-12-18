import type { Login, Upstream } from "../api.ts";
import { Choice } from "../Choice.tsx";
import { Field } from "../Field.tsx";
import { texts } from "../texts.ts";
import { type DraftRoute, PUBLIC, type Target } from "./draft.ts";

interface Properties {
  route: DraftRoute;
  /** Empty if the site has none. */
  siteLogin: string;
  logins: Login[];
  upstreams: Upstream[];
  pathProblems: string[];
  valueProblems: string[];
  onChange: (route: DraftRoute) => void;
  onRemove?: () => void;
}

const TARGETS: Target[] = ["server", "upstream", "root", "redirect"];
const EXAMPLES = {
  server: "http://localhost:8080",
  root: "/srv/www",
  redirect: "https://example.com{uri}",
};

export function RouteFields(properties: Properties) {
  const { route, siteLogin, logins, upstreams, pathProblems, valueProblems } = properties;
  const { onChange, onRemove } = properties;
  const { path, target, value } = route;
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
      {onRemove && (
        <button type="button" className="quiet" onClick={onRemove}>
          {texts.removeRoute}
        </button>
      )}
    </fieldset>
  );
}
