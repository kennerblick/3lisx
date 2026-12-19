import { type FormEvent, useState } from "react";
import { activate, ApiError, type Edited } from "./api.ts";
import { Comparison } from "./Comparison.tsx";
import { Failure } from "./Failure.tsx";
import { Field } from "./Field.tsx";
import { Findings } from "./Findings.tsx";
import { texts } from "./texts.ts";
import { messageOf } from "./useLoad.ts";

interface Properties {
  before: string;
  edited: Edited;
  /** The page after the activation. */
  next: string;
  mayActivate: boolean;
  onBack: () => void;
}

/** Nothing becomes active before people have seen the difference. */
export function Review({ before, edited, next, mayActivate, onBack }: Properties) {
  return (
    <>
      <h2>{texts.comparison}</h2>
      <Comparison before={before} after={edited.configuration} />
      <Findings result={edited} />
      {mayActivate ? (
        <Activation edited={edited} next={next} onBack={onBack} />
      ) : (
        <Handover configuration={edited.configuration} onBack={onBack} />
      )}
    </>
  );
}

/** For those who can prepare a change, but not activate it. */
function Handover({ configuration, onBack }: { configuration: string; onBack: () => void }) {
  const save = () => {
    const url = URL.createObjectURL(new Blob([configuration], { type: "application/toml" }));
    const link = document.createElement("a");
    link.href = url;
    link.download = "config.toml";
    link.click();
    URL.revokeObjectURL(url);
  };
  return (
    <>
      <p>{texts.onlyAdministrators}</p>
      <div className="buttons">
        <button type="button" onClick={save}>
          {texts.saveConfiguration}
        </button>
        <button type="button" className="quiet" onClick={onBack}>
          {texts.back}
        </button>
      </div>
    </>
  );
}

function Activation({ edited, next, onBack }: Pick<Properties, "edited" | "next" | "onBack">) {
  const [comment, setComment] = useState("");
  const [failure, setFailure] = useState("");
  const [busy, setBusy] = useState(false);

  const submit = (event: FormEvent) => {
    event.preventDefault();
    setBusy(true);
    setFailure("");
    activate(edited, comment).then(
      () => {
        window.location.hash = next;
      },
      (error: unknown) => {
        const outdated = error instanceof ApiError && error.status === 412;
        setFailure(outdated ? texts.outdated : messageOf(error));
        setBusy(false);
      },
    );
  };

  return (
    <form onSubmit={submit}>
      <Field
        label={texts.comment}
        hint={texts.commentHint}
        required={false}
        maxLength={200}
        value={comment}
        onValue={setComment}
      />
      {failure && <Failure text={failure} />}
      <div className="buttons">
        <button type="submit" disabled={busy}>
          {texts.activate}
        </button>
        <button type="button" className="quiet" onClick={onBack}>
          {texts.back}
        </button>
      </div>
    </form>
  );
}
