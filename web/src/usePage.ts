import { useSyncExternalStore } from "react";

function subscribe(changed: () => void) {
  window.addEventListener("hashchange", changed);
  return () => window.removeEventListener("hashchange", changed);
}

/** The part of the address after `#`. Links and the back button work without a library. */
export function usePage(): string {
  return useSyncExternalStore(subscribe, () => window.location.hash.slice(1));
}
