import { useState } from "react";
import { type Account, logOut } from "./api.ts";
import { Failure } from "./Failure.tsx";
import { Overview } from "./pages/Overview.tsx";
import { Password } from "./pages/Password.tsx";
import { texts } from "./texts.ts";
import { usePage } from "./usePage.ts";

interface Properties {
  account: Account;
  onLeave: (reason: string) => void;
}

/** Navigation and the current page. */
export function Frame({ account, onLeave }: Properties) {
  const page = usePage();
  const [failure, setFailure] = useState("");

  const leave = () => {
    logOut().then(
      () => onLeave(""),
      () => setFailure(texts.unreachable),
    );
  };
  const link = (target: string, text: string) => (
    <a href={`#${target}`} aria-current={page === target ? "page" : undefined}>
      {text}
    </a>
  );

  return (
    <>
      <header>
        <strong>3lisx</strong>
        <nav aria-label={texts.navigation}>
          {link("", texts.overview)}
          {link("password", texts.changePassword)}
        </nav>
        <span className="account">
          {account.name} ({texts.roles[account.role]})
        </span>
        <button type="button" className="quiet" onClick={leave}>
          {texts.logOut}
        </button>
      </header>
      <main>
        {failure && <Failure text={failure} />}
        {page === "password" ? (
          <Password name={account.name} onChanged={() => onLeave(texts.passwordChanged)} />
        ) : (
          <Overview />
        )}
      </main>
    </>
  );
}
