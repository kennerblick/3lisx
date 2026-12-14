import { texts } from "../texts.ts";

/** The only time that they can be seen. */
export function RecoveryCodes({ codes, onStored }: { codes: string[]; onStored: () => void }) {
  return (
    <>
      <output>{texts.factorAdded}</output>
      <h2>{texts.recoveryCodes}</h2>
      <p>{texts.recoveryCodesHint}</p>
      <pre aria-label={texts.recoveryCodes}>{codes.join("\n")}</pre>
      <div className="buttons">
        <button type="button" onClick={onStored}>
          {texts.codesStored}
        </button>
      </div>
    </>
  );
}
