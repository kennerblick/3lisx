import { useCallback, useEffect, useState } from "react";
import { type Account, ApiError, getAccount, whenSessionEnds } from "./api.ts";
import { Failure } from "./Failure.tsx";
import { Frame } from "./Frame.tsx";
import { Login } from "./pages/Login.tsx";
import { texts } from "./texts.ts";

type State = "loading" | "logged out" | "failed" | Account;

export function App() {
  const [state, setState] = useState<State>("loading");
  const [notice, setNotice] = useState("");

  const load = useCallback(() => {
    getAccount().then(setState, (error: unknown) => {
      setState(error instanceof ApiError && error.status === 401 ? "logged out" : "failed");
    });
  }, []);

  useEffect(() => {
    whenSessionEnds(() => setState("logged out"));
    load();
  }, [load]);

  const logIn = (account: Account) => {
    setNotice("");
    setState(account);
  };
  const leave = (reason: string) => {
    setNotice(reason);
    setState("logged out");
  };

  switch (state) {
    case "loading":
      return <p className="alone">{texts.loading}</p>;
    case "failed":
      return (
        <main className="alone">
          <Failure text={texts.unreachable} retry={load} />
        </main>
      );
    case "logged out":
      return <Login notice={notice} onLogin={logIn} />;
    default:
      return <Frame account={state} onLeave={leave} />;
  }
}
