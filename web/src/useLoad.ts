import { useCallback, useEffect, useState } from "react";
import { ApiError } from "./api.ts";
import { texts } from "./texts.ts";

/** Calls `load`, which must always be the same function, and again with `reload`. */
export function useLoad<T>(load: () => Promise<T>) {
  const [content, setContent] = useState<T>();
  const [failure, setFailure] = useState("");

  const reload = useCallback(() => {
    load().then(
      (loaded) => {
        setContent(loaded);
        setFailure("");
      },
      (error: unknown) => {
        setContent(undefined);
        setFailure(messageOf(error));
      },
    );
  }, [load]);
  useEffect(reload, [reload]);

  return { content, failure, reload };
}

export function messageOf(error: unknown): string {
  return error instanceof ApiError ? error.message : texts.unreachable;
}
