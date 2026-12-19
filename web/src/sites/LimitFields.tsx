import { Field, Problems } from "../Field.tsx";
import { texts } from "../texts.ts";
import { type DraftLimit, SUGGESTED_LIMIT } from "./draft.ts";

interface Properties {
  label: string;
  limit: DraftLimit | null;
  problems: string[];
  onChange: (limit: DraftLimit | null) => void;
}

export function LimitFields({ label, limit, problems, onChange }: Properties) {
  return (
    <fieldset>
      <legend>{texts.limit}</legend>
      <label className="check">
        <input
          type="checkbox"
          checked={limit !== null}
          onChange={(event) => onChange(event.target.checked ? SUGGESTED_LIMIT : null)}
        />
        {label}
      </label>
      {limit && (
        <>
          <Field
            label={texts.requestsPerSecond}
            hint={texts.requestsPerSecondHint}
            type="number"
            min={1}
            value={limit.rate}
            onValue={(rate) => onChange({ ...limit, rate })}
          />
          <Field
            label={texts.burst}
            hint={texts.burstHint}
            type="number"
            min={1}
            value={limit.burst}
            onValue={(burst) => onChange({ ...limit, burst })}
          />
        </>
      )}
      <Problems problems={problems} />
    </fieldset>
  );
}
