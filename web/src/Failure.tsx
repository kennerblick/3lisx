import { texts } from "./texts.ts";

export function Failure({ text, retry }: { text: string; retry?: () => void }) {
  return (
    <div className="failure" role="alert">
      <p>{text}</p>
      {retry && (
        <button type="button" className="quiet" onClick={retry}>
          {texts.retry}
        </button>
      )}
    </div>
  );
}
