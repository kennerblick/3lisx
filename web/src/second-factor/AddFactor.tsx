import { addSecondFactor, type Proposal } from "../api.ts";
import { texts } from "../texts.ts";
import { ProofForm } from "./ProofForm.tsx";
import { QrCode } from "./QrCode.tsx";

interface Properties {
  name: string;
  proposal: Proposal;
  onAdded: (recoveryCodes: string[]) => void;
}

export function AddFactor({ name, proposal, onAdded }: Properties) {
  const { secret, uri, qr_code } = proposal;
  return (
    <>
      <p>{texts.scan}</p>
      <QrCode rows={qr_code} label={texts.qrCode} />
      <p>
        {texts.orType} <code>{secret}</code>
      </p>
      <p>
        <a href={uri}>{texts.openApp}</a>
      </p>
      <ProofForm
        name={name}
        codeHint={texts.newCodeHint}
        action={texts.switchOn}
        send={async (password, code) => onAdded(await addSecondFactor(password, secret, code))}
      />
    </>
  );
}
