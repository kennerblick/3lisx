import { useState } from "react";
import { getSecondFactor, proposeSecondFactor, type Proposal } from "../api.ts";
import { Failure } from "../Failure.tsx";
import { Loading } from "../Loading.tsx";
import { AddFactor } from "../second-factor/AddFactor.tsx";
import { RecoveryCodes } from "../second-factor/RecoveryCodes.tsx";
import { RemoveFactor } from "../second-factor/RemoveFactor.tsx";
import { texts } from "../texts.ts";
import { messageOf, useLoad } from "../useLoad.ts";

/** Switches the code of an authenticator app on and off. */
export function SecondFactor({ name }: { name: string }) {
  const { content: state, failure, reload } = useLoad(getSecondFactor);
  const [codes, setCodes] = useState<string[]>();

  const finish = () => {
    setCodes(undefined);
    reload();
  };
  const content = () => {
    if (codes) {
      return <RecoveryCodes codes={codes} onStored={finish} />;
    }
    if (!state) {
      return <Loading failure={failure} reload={reload} />;
    }
    return state.active ? (
      <RemoveFactor name={name} codesLeft={state.recovery_codes} onRemoved={reload} />
    ) : (
      <Start name={name} onAdded={setCodes} />
    );
  };

  return (
    <>
      <h1>{texts.secondFactor}</h1>
      {content()}
    </>
  );
}

function Start({ name, onAdded }: { name: string; onAdded: (codes: string[]) => void }) {
  const [proposal, setProposal] = useState<Proposal>();
  const [failure, setFailure] = useState("");

  if (proposal) {
    return <AddFactor name={name} proposal={proposal} onAdded={onAdded} />;
  }
  const start = () => {
    setFailure("");
    proposeSecondFactor().then(setProposal, (error: unknown) => setFailure(messageOf(error)));
  };
  return (
    <>
      <p>{texts.secondFactorHint}</p>
      {failure && <Failure text={failure} />}
      <button type="button" onClick={start}>
        {texts.setUp}
      </button>
    </>
  );
}
