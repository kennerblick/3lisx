import type { FormEvent } from "react";
import type { Problem } from "../api.ts";
import { Choice } from "../Choice.tsx";
import { Field, Problems } from "../Field.tsx";
import { texts } from "../texts.ts";
import {
  AUTOMATIC,
  type Draft,
  type DraftRoute,
  newRoute,
  needsCertificate,
  type Parts,
} from "./draft.ts";
import { HeaderFields } from "./HeaderFields.tsx";
import { LimitFields } from "./LimitFields.tsx";
import { RouteFields } from "./RouteFields.tsx";

interface Properties {
  draft: Draft;
  parts: Parts;
  isNew: boolean;
  problems: Problem[];
  /** Where problems of this site are reported, for example `site[2]`. */
  place: string;
  onChange: (draft: Draft) => void;
  onSubmit: () => void;
  onRemove: () => void;
}

export function SiteForm(properties: Properties) {
  const { draft, parts, isNew, problems, place, onChange, onSubmit, onRemove } = properties;
  const set = (part: Partial<Draft>) => onChange({ ...draft, ...part });
  const at = (field: string) => problems.filter((one) => one.at.startsWith(`${place}.${field}`));
  const messages = (field: string) => at(field).map(({ message }) => message);

  const headerPlace = (name: string) => `headers.${name}`;
  const routePlace = (index: number) => `route[${index}]`;
  const shown = [
    "name",
    "hosts",
    "listeners",
    "certificate",
    "login",
    "limit",
    "max_body_mib",
    ...Object.keys(draft.headers).map(headerPlace),
    ...draft.routes.map((_, i) => routePlace(i)),
  ];
  const placed = new Set(shown.flatMap(at));
  const others = problems.filter((one) => !placed.has(one));

  const toggle = (name: string, on: boolean) => {
    const rest = draft.listeners.filter((other) => other !== name);
    set({ listeners: on ? [...rest, name] : rest });
  };
  const setRoute = (changed: DraftRoute) =>
    set({ routes: draft.routes.map((route) => (route.id === changed.id ? changed : route)) });
  const removeRoute = (id: number) =>
    set({ routes: draft.routes.filter((route) => route.id !== id) });
  const submit = (event: FormEvent) => {
    event.preventDefault();
    onSubmit();
  };

  return (
    <form onSubmit={submit}>
      <Field
        label={texts.name}
        hint={texts.nameHint}
        readOnly={!isNew}
        pattern="[A-Za-z0-9._\-]+"
        value={draft.name}
        onValue={(name) => set({ name })}
        problems={messages("name")}
      />
      <Field
        label={texts.hosts}
        hint={texts.hostsHint}
        placeholder="example.com www.example.com"
        value={draft.hosts}
        onValue={(hosts) => set({ hosts })}
        problems={messages("hosts")}
      />
      <fieldset>
        <legend>{texts.listeners}</legend>
        {parts.listeners.map(({ name, address, protocol }) => (
          <label key={name} className="check">
            <input
              type="checkbox"
              checked={draft.listeners.includes(name)}
              onChange={(event) => toggle(name, event.target.checked)}
            />
            {name} ({protocol.toUpperCase()}, {address})
          </label>
        ))}
        <Problems problems={messages("listeners")} />
      </fieldset>
      {needsCertificate(draft, parts) && (
        <Choice
          label={texts.certificate}
          value={draft.certificate}
          onValue={(certificate) => set({ certificate })}
          options={[
            ["", texts.pleaseChoose],
            [AUTOMATIC, texts.automaticCertificate],
            ...parts.certificates.map(({ name }): [string, string] => [name, name]),
          ]}
          problems={messages("certificate")}
        />
      )}
      {parts.logins.length > 0 && (
        <Choice
          label={texts.siteLogin}
          value={draft.login}
          onValue={(login) => set({ login })}
          options={[
            ["", texts.openToEverybody],
            ...parts.logins.map(({ name }): [string, string] => [name, name]),
          ]}
          problems={messages("login")}
        />
      )}
      <LimitFields
        label={texts.limitRequests}
        limit={draft.limit}
        problems={messages("limit")}
        onChange={(limit) => set({ limit })}
      />
      <Field
        label={texts.maxBody}
        hint={texts.maxBodyHint}
        type="number"
        min={1}
        required={false}
        value={draft.maxBody}
        onValue={(maxBody) => set({ maxBody })}
        problems={messages("max_body_mib")}
      />
      <div className="field">
        <label className="check">
          <input
            type="checkbox"
            checked={draft.compressBackend}
            aria-describedby="compress-backend-hint"
            onChange={(event) => set({ compressBackend: event.target.checked })}
          />
          {texts.compressBackend}
        </label>
        <small id="compress-backend-hint">{texts.compressBackendHint}</small>
      </div>
      <div className="field">
        <label className="check">
          <input
            type="checkbox"
            checked={draft.cache}
            aria-describedby="cache-hint"
            onChange={(event) => set({ cache: event.target.checked })}
          />
          {texts.cache}
        </label>
        <small id="cache-hint">{texts.cacheHint}</small>
      </div>
      <div className="field">
        <label className="check">
          <input
            type="checkbox"
            checked={draft.logQuery}
            aria-describedby="log-query-hint"
            onChange={(event) => set({ logQuery: event.target.checked })}
          />
          {texts.logQuery}
        </label>
        <small id="log-query-hint">{texts.logQueryHint}</small>
      </div>
      <HeaderFields
        headers={draft.headers}
        problems={(name) => messages(headerPlace(name))}
        onChange={(headers) => set({ headers })}
      />
      {draft.routes.map((route, index) => (
        <RouteFields
          key={route.id}
          route={route}
          siteLogin={draft.login}
          logins={parts.logins}
          upstreams={parts.upstreams}
          pathProblems={messages(`${routePlace(index)}.path`)}
          endingProblems={messages(`${routePlace(index)}.ending`)}
          limitProblems={messages(`${routePlace(index)}.limit`)}
          valueProblems={at(routePlace(index))
            .filter((one) => !/\.(path|ending|limit\..+)$/.test(one.at))
            .map(({ message }) => message)}
          onChange={setRoute}
          onRemove={draft.routes.length > 1 ? () => removeRoute(route.id) : undefined}
        />
      ))}
      <button
        type="button"
        className="quiet"
        onClick={() => set({ routes: [...draft.routes, newRoute()] })}
      >
        {texts.addRoute}
      </button>
      {others.length > 0 && (
        <div role="alert">
          <Problems problems={others.map((one) => `${one.at}: ${one.message}`)} />
        </div>
      )}
      <div className="buttons">
        <button type="submit">{texts.review}</button>
        {!isNew && (
          <button type="button" className="quiet" onClick={onRemove}>
            {texts.removeSite}
          </button>
        )}
      </div>
    </form>
  );
}
