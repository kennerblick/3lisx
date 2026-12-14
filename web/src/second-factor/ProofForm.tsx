import { type FormEvent, useState } from "react";
import { ApiError } from "../api.ts";
import { Failure } from "../Failure.tsx";
import { Field } from "../Field.tsx";
import { texts } from "../texts.ts";
import { CodeField } from "./CodeField.tsx";

interface Properties {
  name: string;
  codeHint: string;
  action: string;
  /** Replaces this form if it succeeds. */
  send: (password: string, code: string) => Promise<void>;
}

/** Asks for the password and a code. */
export function ProofForm({ name, codeHint, action, send }: Properties) {
  const [password, setPassword] = useState("");
  const [code, setCode] = useState("");
  const [failure, setFailure] = useState("");
  const [busy, setBusy] = useState(false);

  const submit = (event: FormEvent) => {
    event.preventDefault();
    setBusy(true);
    setFailure("");
    send(password, code).catch((error: unknown) => {
      setFailure(explain(error));
      setBusy(false);
    });
  };

  return (
    <form onSubmit={submit}>
      {/* Tells password managers whose password this is. */}
      <input type="hidden" autoComplete="username" value={name} />
      <Field
        label={texts.currentPassword}
        type="password"
        value={password}
        onValue={setPassword}
        autoComplete="current-password"
      />
      <CodeField hint={codeHint} value={code} onValue={setCode} />
      {failure && <Failure text={failure} />}
      <button type="submit" disabled={busy}>
        {action}
      </button>
    </form>
  );
}

function explain(error: unknown): string {
  if (!(error instanceof ApiError)) {
    return texts.unreachable;
  }
  switch (error.status) {
    case 403:
      return error.reason ? texts.wrongCode : texts.wrongPassword;
    case 429:
      return texts.tooManyAttempts;
    default:
      return error.message;
  }
}
