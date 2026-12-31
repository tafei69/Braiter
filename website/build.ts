import { mkdir } from "node:fs/promises";
import { join } from "node:path";
import { CHAPTERS } from "./src/curriculum.ts";
import { renderHomePage, renderLessonPage } from "./src/render.ts";

const WEBSITE_DIR = import.meta.dir;
const I18N_DIR = join(WEBSITE_DIR, "assets", "i18n");
const REQUIRED_LANGS = ["en", "zh_tw", "zh_cn", "ja", "es", "ar", "ko", "ru"];

function compareTree(ref: unknown, cur: unknown, path: string, errors: string[]): void {
  if (Array.isArray(ref) !== Array.isArray(cur)) {
    errors.push(`array mismatch at ${path}`);
    return;
  }
  if (Array.isArray(ref) && Array.isArray(cur)) {
    if (ref.length !== cur.length) {
      errors.push(`length mismatch at ${path}: expected ${ref.length}, got ${cur.length}`);
      return;
    }
    for (let i = 0; i < ref.length; i++) {
      compareTree(ref[i], cur[i], `${path}[${i}]`, errors);
    }
    return;
  }
  if (ref && typeof ref === "object") {
    if (!cur || typeof cur !== "object") {
      errors.push(`object mismatch at ${path}`);
      return;
    }
    const rKeys = Object.keys(ref as Record<string, unknown>).sort();
    const cKeys = Object.keys(cur as Record<string, unknown>).sort();
    if (JSON.stringify(rKeys) !== JSON.stringify(cKeys)) {
      errors.push(`keys mismatch at ${path}: expected [${rKeys.join(",")}], got [${cKeys.join(",")}]`);
      return;
    }
    for (const k of rKeys) {
      compareTree(
        (ref as Record<string, unknown>)[k],
        (cur as Record<string, unknown>)[k],
        `${path}.${k}`,
        errors,
      );
    }
    return;
  }
  if (typeof ref !== typeof cur) {
    errors.push(`type mismatch at ${path}: expected ${typeof ref}, got ${typeof cur}`);
    return;
  }
  if (typeof ref === "string" && typeof cur === "string") {
    if (ref.length > 0 && cur.trim().length === 0) {
      errors.push(`empty translation at ${path}`);
    }
  }
}

export async function validateI18n(): Promise<{ langs: number }> {
  const en = await Bun.file(join(I18N_DIR, "en.json")).json();
  for (const lang of REQUIRED_LANGS) {
    const file = Bun.file(join(I18N_DIR, `${lang}.json`));
    if (!(await file.exists())) {
      throw new Error(`Missing i18n file: assets/i18n/${lang}.json`);
    }
    const data = await file.json();
    const errors: string[] = [];
    compareTree(en, data, lang, errors);
    if (data.code !== lang) {
      errors.push(`code mismatch: expected ${lang}, got ${data.code}`);
    }
    if (errors.length > 0) {
      throw new Error(`i18n parity failed for ${lang}.json:\n  - ${errors.slice(0, 20).join("\n  - ")}`);
    }
  }
  return { langs: REQUIRED_LANGS.length };
}

export async function buildSite(): Promise<{ pages: number; langs: number }> {
  const { langs } = await validateI18n();
  const lessonsDir = join(WEBSITE_DIR, "lessons");
  await mkdir(lessonsDir, { recursive: true });

  await Bun.write(join(WEBSITE_DIR, "index.html"), renderHomePage("./"));

  let pages = 1;
  for (let i = 0; i < CHAPTERS.length; i++) {
    const ch = CHAPTERS[i];
    await Bun.write(join(lessonsDir, `${ch.id}.html`), renderLessonPage(i, "../"));
    pages++;
  }

  return { pages, langs };
}

if (import.meta.main) {
  const result = await buildSite();
  console.log(`[OK] Built ${result.pages} English-default HTML pages with ${result.langs} validated languages into ${WEBSITE_DIR}`);
}
