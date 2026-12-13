import { Failure } from "./Failure.tsx";
import { texts } from "./texts.ts";

/** Shown until `useLoad` has a content. */
export function Loading({ failure, reload }: { failure: string; reload: () => void }) {
  return failure ? <Failure text={failure} retry={reload} /> : <p>{texts.loading}</p>;
}
