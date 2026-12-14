import { useState } from "react";
import { type Account, logOut } from "./api.ts";
import { Failure } from "./Failure.tsx";
import { Certificates } from "./pages/Certificates.tsx";
import { History } from "./pages/History.tsx";
import { Overview } from "./pages/Overview.tsx";
import { Password } from "./pages/Password.tsx";
import { PastVersion } from "./pages/PastVersion.tsx";
import { SecondFactor } from "./pages/SecondFactor.tsx";
import { SecurityCheck } from "./pages/SecurityCheck.tsx";
import { SiteEditor } from "./pages/SiteEditor.tsx";
import { Sites } from "./pages/Sites.tsx";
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
          {link("sites", texts.sites)}
          {link("certificates", texts.certificates)}
          {link("history", texts.history)}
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
        <Page page={page} account={account} onLeave={onLeave} />
      </main>
    </>
  );
}

function Page({ page, account, onLeave }: Properties & { page: string }) {
  const [kind, name] = page.split("/");
  const mayChange = account.role !== "read-only";
  switch (kind) {
    case "sites":
      return <Sites mayChange={mayChange} />;
    case "new-site":
      return <SiteEditor />;
    case "site":
      return <SiteEditor key={name} name={name ?? ""} />;
    case "check":
      return <SecurityCheck key={name} name={name ?? ""} />;
    case "certificates":
      return <Certificates />;
    case "history":
      return <History />;
    case "version":
      return <PastVersion key={name} id={name ?? ""} mayChange={mayChange} />;
    case "password":
      return <Password name={account.name} onChanged={() => onLeave(texts.passwordChanged)} />;
    case "second-factor":
      return <SecondFactor name={account.name} />;
    default:
      return <Overview />;
  }
}
