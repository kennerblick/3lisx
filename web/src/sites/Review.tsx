import { type FormEvent, useState } from "react";
import { activate, ApiError, type Edited } from "../api.ts";
import { Comparison } from "../Comparison.tsx";
import { Failure } from "../Failure.tsx";
import { Field } from "../Field.tsx";
import { texts } from "../texts.ts";
import { messageOf } from "../useLoad.ts";

interface Properties {
  before: string;
  edited: Edited;
  onBack: () => void;
}

/** Nothing becomes active before people have seen the difference. */
export function Review({ before, edited, onBack }: Properties) {
  const [comment, setComment] = useState("");
  const [failure, setFailure] = useState("");
  const [busy, setBusy] = useState(false);

  const submit = (event: FormEvent) => {
    event.preventDefault();
    setBusy(true);
    setFailure("");
    activate(edited, comment).then(
      () => {
        window.location.hash = "sites";
      },
      (error: unknown) => {
        const outdated = error instanceof ApiError && error.status === 412;
        setFailure(outdated ? texts.outdated : messageOf(error));
        setBusy(false);
      },
    );
  };

  return (
    <>
      <h2>{texts.comparison}</h2>
      <Comparison before={before} after={edited.configuration} />
      {edited.problems.length > 0 && (
        <>
          <h2>{texts.warnings}</h2>
          <ul>
            {edited.problems.map(({ at, message }) => (
              <li key={`${at} ${message}`}>
                <code>{at}</code>: {message}
              </li>
            ))}
          </ul>
        </>
      )}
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
    </>
  );
}
