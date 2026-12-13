import { language } from "./texts.ts";

const format = new Intl.DateTimeFormat(language, { dateStyle: "medium", timeStyle: "short" });

export function showTime(time: string): string {
  return format.format(new Date(time));
}
