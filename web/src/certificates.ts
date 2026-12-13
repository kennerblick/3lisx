import type { CertificateState } from "./api.ts";

export type Condition = "missing" | "expired" | "soon" | "valid";

/** 3lisx renews before 90 % of the validity are over. Later, something went wrong. */
export function conditionOf(
  { valid_from, expires }: CertificateState,
  now = Date.now(),
): Condition {
  if (!valid_from || !expires) {
    return "missing";
  }
  const [start, end] = [Date.parse(valid_from), Date.parse(expires)];
  if (now >= end) {
    return "expired";
  }
  return now >= start + 0.9 * (end - start) ? "soon" : "valid";
}

export function needsAttention(certificate: CertificateState): boolean {
  return conditionOf(certificate) !== "valid";
}
