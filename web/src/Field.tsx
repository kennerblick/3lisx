import { type InputHTMLAttributes, useId } from "react";

interface Properties extends InputHTMLAttributes<HTMLInputElement> {
  label: string;
  hint?: string;
  problems?: string[];
  onValue: (value: string) => void;
}

export function Field({ label, hint, problems = [], onValue, ...input }: Properties) {
  const id = useId();
  return (
    <div className="field">
      <label htmlFor={id}>{label}</label>
      <input
        id={id}
        required
        aria-invalid={problems.length > 0}
        aria-describedby={`${id}-hint ${id}-problems`}
        onChange={(event) => onValue(event.target.value)}
        {...input}
      />
      {hint && <small id={`${id}-hint`}>{hint}</small>}
      <Problems id={`${id}-problems`} problems={problems} />
    </div>
  );
}

export function Problems({ id, problems }: { id?: string; problems: string[] }) {
  return (
    <div id={id} className="problems">
      {problems.map((problem) => (
        <p key={problem}>{problem}</p>
      ))}
    </div>
  );
}
