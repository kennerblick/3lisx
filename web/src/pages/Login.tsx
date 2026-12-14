import { type FormEvent, useState } from "react";
import { type Account, ApiError, logIn } from "../api.ts";
import { Failure } from "../Failure.tsx";
import { Field } from "../Field.tsx";
import { CodeField } from "../second-factor/CodeField.tsx";
import { texts } from "../texts.ts";

interface Properties {
  notice: string;
  onLogin: (account: Account) => void;
}

export function Login({ notice, onLogin }: Properties) {
  const [name, setName] = useState("");
  const [password, setPassword] = useState("");
  const [code, setCode] = useState("");
  const [needsCode, setNeedsCode] = useState(false);
  const [failure, setFailure] = useState("");
  const [busy, setBusy] = useState(false);

  const submit = (event: FormEvent) => {
    event.preventDefault();
    setBusy(true);
    setFailure("");
    logIn(name, password, code).then(onLogin, (error: unknown) => {
      if (error instanceof ApiError && error.reason === "code-missing") {
        setNeedsCode(true);
      } else {
        setFailure(explain(error));
      }
      setBusy(false);
    });
  };

  return (
    <main className="alone">
      <h1>3lisx</h1>
      {notice && <output>{notice}</output>}
      <form onSubmit={submit}>
        <Field label={texts.name} value={name} onValue={setName} autoComplete="username" />
        <Field
          label={texts.password}
          type="password"
          value={password}
          onValue={setPassword}
          autoComplete="current-password"
        />
        {needsCode && <CodeField hint={texts.codeHint} value={code} onValue={setCode} />}
        {failure && <Failure text={failure} />}
        <button type="submit" disabled={busy}>
          {texts.logIn}
        </button>
      </form>
      <p className="hint">
        {texts.firstUser} <code>3lisx user create</code>
      </p>
    </main>
  );
}

function explain(error: unknown): string {
  if (!(error instanceof ApiError)) {
    return texts.unreachable;
  }
  switch (error.status) {
    case 401:
      return error.reason ? texts.wrongCode : texts.wrongCredentials;
    case 429:
      return texts.tooManyAttempts;
    default:
      return error.message;
  }
}
