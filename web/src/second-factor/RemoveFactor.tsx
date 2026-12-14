import { removeSecondFactor } from "../api.ts";
import { texts } from "../texts.ts";
import { ProofForm } from "./ProofForm.tsx";

interface Properties {
  name: string;
  codesLeft: number;
  onRemoved: () => void;
}

export function RemoveFactor({ name, codesLeft, onRemoved }: Properties) {
  return (
    <>
      <p>{texts.secondFactorOn}</p>
      <p>
        {texts.codesLeft}: {codesLeft}
      </p>
      <h2>{texts.removeFactor}</h2>
      <p>{texts.removeFactorHint}</p>
      <ProofForm
        name={name}
        codeHint={texts.codeHint}
        action={texts.switchOff}
        send={async (password, code) => {
          await removeSecondFactor(password, code);
          onRemoved();
        }}
      />
    </>
  );
}
