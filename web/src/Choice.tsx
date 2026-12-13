import { useId } from "react";
import { Problems } from "./Field.tsx";

interface Properties {
  label: string;
  value: string;
  /** Value and text. */
  options: [string, string][];
  problems?: string[];
  onValue: (value: string) => void;
}

export function Choice({ label, value, options, problems = [], onValue }: Properties) {
  const id = useId();
  return (
    <div className="field">
      <label htmlFor={id}>{label}</label>
      <select
        id={id}
        value={value}
        aria-invalid={problems.length > 0}
        aria-describedby={`${id}-problems`}
        onChange={(event) => onValue(event.target.value)}
      >
        {options.map(([name, text]) => (
          <option key={name} value={name}>
            {text}
          </option>
        ))}
      </select>
      <Problems id={`${id}-problems`} problems={problems} />
    </div>
  );
}
