import { Field } from "../Field.tsx";
import { texts } from "../texts.ts";

interface Properties {
  hint: string;
  value: string;
  onValue: (code: string) => void;
}

/** Apps show their codes with a space in the middle. */
export function CodeField({ hint, value, onValue }: Properties) {
  return (
    <Field
      label={texts.code}
      hint={hint}
      value={value}
      onValue={(code) => onValue(code.replaceAll(/\s/g, ""))}
      autoComplete="one-time-code"
      autoCapitalize="none"
      spellCheck={false}
    />
  );
}
