import { readFileSync } from "node:fs";
import { parse } from "yaml";

export type TestLocale = "ja" | "en";
const catalogs: Record<TestLocale, Record<string, unknown>> = {
  ja: parse(readFileSync(new URL("../../src/locales/ja.yaml", import.meta.url), "utf8")),
  en: parse(readFileSync(new URL("../../src/locales/en.yaml", import.meta.url), "utf8"))
};

export function text(locale: TestLocale, key: string, params: Record<string, string | number> = {}): string {
  const template = key.split(".").reduce<unknown>((value, part) => (
    value && typeof value === "object" ? (value as Record<string, unknown>)[part] : undefined
  ), catalogs[locale]);
  if (typeof template !== "string") throw new Error(`Missing test translation: ${locale}.${key}`);
  return template.replace(/\{(\w+)\}/g, (placeholder, name: string) => String(params[name] ?? placeholder));
}
