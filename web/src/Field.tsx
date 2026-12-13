import { type InputHTMLAttributes, useId } from "react";

interface Properties extends InputHTMLAttributes<HTMLInputElement> {
  label: string;
  hint?: string;
  onValue: (value: string) => void;
}

export function Field({ label, hint, onValue, ...input }: Properties) {
  const id = useId();
  const hintId = hint && `${id}-hint`;
  return (
    <div className="field">
      <label htmlFor={id}>{label}</label>
      <input
        id={id}
        required
        aria-describedby={hintId}
        onChange={(event) => onValue(event.target.value)}
        {...input}
      />
      {hint && <small id={hintId}>{hint}</small>}
    </div>
  );
}
