import { Field } from "../Field.tsx";
import { texts } from "../texts.ts";

type Headers = Record<string, string>;

interface Properties {
  headers: Headers;
  problems: (name: string) => string[];
  onChange: (headers: Headers) => void;
}

const SUGGESTED: Headers = {
  "Strict-Transport-Security": "max-age=31536000",
  "X-Content-Type-Options": "nosniff",
  "X-Frame-Options": "DENY",
  Server: "",
};

/** The suggested headers and those that are only in the file. */
function rows(headers: Headers): string[] {
  const used = Object.keys(headers);
  const unused = Object.keys(SUGGESTED).filter(
    (name) => !used.some((other) => other.toLowerCase() === name.toLowerCase()),
  );
  return [...used, ...unused].sort();
}

export function HeaderFields({ headers, problems, onChange }: Properties) {
  const toggle = (name: string, on: boolean) => {
    const { [name]: _, ...rest } = headers;
    onChange(on ? { ...rest, [name]: SUGGESTED[name] ?? "" } : rest);
  };
  return (
    <fieldset>
      <legend>{texts.headers}</legend>
      <small>{texts.headersHint}</small>
      {rows(headers).map((name) => {
        const value = headers[name];
        return (
          <div key={name} className="field">
            <label className="check">
              <input
                type="checkbox"
                checked={value !== undefined}
                onChange={(event) => toggle(name, event.target.checked)}
              />
              {name}
            </label>
            {texts.headerHints[name] && <small>{texts.headerHints[name]}</small>}
            {value !== undefined && (
              <Field
                label={texts.valueOf(name)}
                required={false}
                value={value}
                onValue={(next) => onChange({ ...headers, [name]: next })}
                problems={problems(name)}
              />
            )}
          </div>
        );
      })}
    </fieldset>
  );
}
