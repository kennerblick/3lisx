import { type FormEvent, useState } from "react";
import { ApiError, changePassword } from "../api.ts";
import { Failure } from "../Failure.tsx";
import { Field } from "../Field.tsx";
import { CodeField } from "../second-factor/CodeField.tsx";
import { texts } from "../texts.ts";

interface Properties {
  name: string;
  onChanged: () => void;
}

export function Password({ name, onChanged }: Properties) {
  const [current, setCurrent] = useState("");
  const [password, setPassword] = useState("");
  const [repeated, setRepeated] = useState("");
  const [code, setCode] = useState("");
  const [needsCode, setNeedsCode] = useState(false);
  const [failure, setFailure] = useState("");
  const [busy, setBusy] = useState(false);

  const submit = (event: FormEvent) => {
    event.preventDefault();
    if (password !== repeated) {
      setFailure(texts.passwordsDiffer);
      return;
    }
    setBusy(true);
    setFailure("");
    changePassword(current, password, code).then(onChanged, (error: unknown) => {
      if (error instanceof ApiError && error.reason === "code-missing") {
        setNeedsCode(true);
      } else {
        setFailure(explain(error));
      }
      setBusy(false);
    });
  };

  return (
    <>
      <h1>{texts.changePassword}</h1>
      <form onSubmit={submit}>
        {/* Tells password managers whose password this is. */}
        <input type="hidden" autoComplete="username" value={name} />
        <Field
          label={texts.currentPassword}
          type="password"
          value={current}
          onValue={setCurrent}
          autoComplete="current-password"
        />
        <Field
          label={texts.newPassword}
          hint={texts.passwordRules}
          type="password"
          minLength={12}
          value={password}
          onValue={setPassword}
          autoComplete="new-password"
        />
        <Field
          label={texts.repeatPassword}
          type="password"
          value={repeated}
          onValue={setRepeated}
          autoComplete="new-password"
        />
        {needsCode && <CodeField hint={texts.codeHint} value={code} onValue={setCode} />}
        {failure && <Failure text={failure} />}
        <button type="submit" disabled={busy}>
          {texts.changePassword}
        </button>
      </form>
      <p>
        <a href="#second-factor">{texts.secondFactor}</a>
      </p>
      <p>
        <a href="#sessions">{texts.sessions}</a>
      </p>
    </>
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
