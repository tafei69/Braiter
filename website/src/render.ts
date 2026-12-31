import enDict from "../assets/i18n/en.json";
import {
  BENCHMARKS,
  CHAPTERS,
  HERO_DEMOS,
  RELEASES,
  SITE_META,
  SORT_BENCHMARKS,
  escapeHtml,
  highlightCode,
  type Chapter,
  type LessonTable,
} from "./curriculum.ts";

type ActivePage = "home" | "lesson" | "not-found";

const GITHUB_URL = "https://github.com/tafei69/braiter";
const RELEASES_URL = `${GITHUB_URL}/releases/tag/v1.0.0`;

const LANG_OPTIONS = [
  { code: "en", label: "English" },
  { code: "zh_tw", label: "繁體中文" },
  { code: "zh_cn", label: "简体中文" },
  { code: "ja", label: "日本語" },
  { code: "es", label: "Español" },
  { code: "ar", label: "العربية" },
  { code: "ko", label: "한국어" },
  { code: "ru", label: "Русский" },
];

const GROUP_KEY_MAP: Record<string, string> = {
  "入門基礎": "getting_started",
  "進階核心": "advanced_core",
  "全端開發": "fullstack",
  "桌面與遊戲": "desktop_game",
  "生態與擴充": "ecosystem",
  "參考手冊": "reference",
};

type Dict = typeof enDict;
type ChapterDict = Dict["chapters"][keyof Dict["chapters"]];

function getChapterDict(id: string): ChapterDict {
  const rec = (enDict.chapters as Record<string, ChapterDict>)[id];
  if (!rec) throw new Error(`Missing English i18n entry for chapter: ${id}`);
  return rec;
}

function getGroupKey(rawGroup: string): string {
  const k = GROUP_KEY_MAP[rawGroup];
  if (!k) throw new Error(`Unmapped group name: ${rawGroup}`);
  return k;
}

function getGroupLabel(groupKey: string): string {
  return (enDict.groups as Record<string, string>)[groupKey] ?? groupKey;
}

function safeJsonForScript(value: unknown): string {
  return JSON.stringify(value)
    .replace(/</g, "\\u003c")
    .replace(/\u2028/g, "\\u2028")
    .replace(/\u2029/g, "\\u2029");
}

function renderLogoSvg(className: string, size: number): string {
  return `<svg class="${escapeHtml(className)}" xmlns="http://www.w3.org/2000/svg" viewBox="0 0 256 256" width="${size}" height="${size}" aria-hidden="true">
    <path class="lg-amber" d="M 153 120 L 203 148 L 203 196 L 159 228 L 88 228 L 88 192 L 149 192 L 167 179 L 167 162 L 127 134 Z"/>
    <path class="lg-amber-d" d="M 127 134 L 153 120 L 173 131 L 147 148 Z"/>
    <path class="lg-amber-d" d="M 88 192 L 106 192 L 106 228 L 88 228 Z"/>
    <path class="lg-cyan" d="M 88 28 L 157 28 L 191 56 L 191 102 L 88 160 L 88 124 L 155 86 L 155 72 L 145 64 L 88 64 Z"/>
    <path class="lg-cyan-d" d="M 88 28 L 106 28 L 106 64 L 88 64 Z"/>
    <path class="lg-cyan-d" d="M 88 124 L 106 114 L 106 150 L 88 160 Z"/>
    <path class="lg-pillar" d="M 65 28 L 89 28 L 89 228 L 65 228 L 53 216 L 53 40 Z"/>
</svg>`;
}

function buildEnglishSearchIndex(basePath: string) {
  return CHAPTERS.map((ch) => {
    const cd = getChapterDict(ch.id);
    return {
      title: `${ch.num}. ${cd.title}`,
      summary: cd.summary,
      url: `${basePath}lessons/${ch.id}.html`,
      group: getGroupLabel(getGroupKey(ch.group)),
    };
  });
}

function buildChapterMeta() {
  return CHAPTERS.map((ch) => ({
    id: ch.id,
    num: ch.num,
    groupKey: getGroupKey(ch.group),
  }));
}

interface LayoutOptions {
  page: ActivePage;
  pageTitle: string;
  basePath: string;
  activeChapter?: Chapter | null;
  bodyHtml: string;
}

function renderSidebar(page: ActivePage, basePath: string, activeChapter?: Chapter | null): string {
  const grouped = new Map<string, Chapter[]>();
  for (const ch of CHAPTERS) {
    const gKey = getGroupKey(ch.group);
    const list = grouped.get(gKey);
    if (list) list.push(ch);
    else grouped.set(gKey, [ch]);
  }

  const groupHtml = Array.from(grouped.entries())
    .map(([gKey, items]) => {
      const liHtml = items
        .map((item) => {
          const isActive = activeChapter != null && activeChapter.id === item.id;
          const currentAttr = isActive ? ' aria-current="page"' : "";
          const cd = getChapterDict(item.id);
          return `                <li><a href="${basePath}lessons/${escapeHtml(item.id)}.html"${currentAttr} data-i18n-prefix="chapters.${escapeHtml(item.id)}.title" data-i18n-prefix-text="${escapeHtml(item.num)}. ">${escapeHtml(item.num)}. ${escapeHtml(cd.title)}</a></li>`;
        })
        .join("\n");
      return `    <section class="toc-group">
        <h2 data-i18n="groups.${escapeHtml(gKey)}">${escapeHtml(getGroupLabel(gKey))}</h2>
        <ul>
${liHtml}
        </ul>
    </section>`;
    })
    .join("\n");

  return `<aside class="doc-sidebar" aria-label="${escapeHtml(enDict.ui.sidebarAriaLabel)}" data-i18n-aria="ui.sidebarAriaLabel">
    <section class="toc-group">
        <h2 data-i18n="ui.sidebarOverview">${escapeHtml(enDict.ui.sidebarOverview)}</h2>
        <ul>
            <li><a href="${basePath}index.html"${page === "home" ? ' aria-current="page"' : ""} data-i18n="ui.navHome">${escapeHtml(enDict.ui.navHome)}</a></li>
        </ul>
    </section>
${groupHtml}
</aside>`;
}

function renderLayout(opts: LayoutOptions): string {
  const { page, pageTitle, basePath, activeChapter = null, bodyHtml } = opts;
  const searchJson = safeJsonForScript(buildEnglishSearchIndex(basePath));
  const chapterMetaJson = safeJsonForScript(buildChapterMeta());
  const pageInfoJson = safeJsonForScript({
    page,
    chapterId: activeChapter ? activeChapter.id : null,
    chapterNum: activeChapter ? activeChapter.num : null,
  });

  const langOptionsHtml = LANG_OPTIONS.map(
    (opt) => `                    <option value="${opt.code}">${escapeHtml(opt.label)}</option>`,
  ).join("\n");

  const mainContent =
    page === "home"
      ? `<main id="main-content" class="home-container">\n${bodyHtml}\n</main>`
      : `<div class="doc-layout">\n${renderSidebar(page, basePath, activeChapter)}\n<main id="main-content" class="doc-main">\n${bodyHtml}\n</main>\n</div>`;

  return `<!DOCTYPE html>
<html lang="en" dir="ltr">
<head>
    <meta charset="utf-8">
    <meta name="viewport" content="width=device-width, initial-scale=1">
    <meta name="color-scheme" content="light dark">
    <link rel="icon" type="image/svg+xml" href="${basePath}assets/favicon.svg">
    <script>
    try {
        var s = localStorage.getItem("color-scheme");
        if (s === "light" || s === "dark") {
            document.querySelector('meta[name="color-scheme"]').content = s;
        }
        var lp = new URLSearchParams(window.location.search).get("lang");
        if (lp) {
            var norm = lp.trim().toLowerCase().replace(/-/g, "_");
            if (norm === "ar" || norm.indexOf("ar_") === 0) {
                document.documentElement.dir = "rtl";
                document.documentElement.lang = "ar";
            } else if (norm === "zh_tw" || norm === "zh_hant" || norm === "zh_hk") {
                document.documentElement.lang = "zh-Hant";
            } else if (norm === "zh_cn" || norm === "zh_hans" || norm === "zh_sg" || norm === "zh") {
                document.documentElement.lang = "zh-Hans";
            } else if (["ja","es","ko","ru","en"].indexOf(norm) >= 0) {
                document.documentElement.lang = norm;
            }
        }
    } catch (_) {}
    </script>
    <title>${escapeHtml(pageTitle)}</title>
    <meta name="description" content="${escapeHtml(enDict.meta.tagline)}">
    <link rel="stylesheet" href="${basePath}assets/style.css">
    <script>window.__BRAITER_BASE__ = ${safeJsonForScript(basePath)}; window.__BRAITER_PAGE__ = ${pageInfoJson}; window.__BRAITER_CHAPTER_META__ = ${chapterMetaJson}; window.__BRAITER_SEARCH__ = ${searchJson};</script>
    <script src="${basePath}assets/app.js" defer></script>
</head>
<body>
<a class="skip-link" href="#main-content" data-i18n="ui.skipToContent">${escapeHtml(enDict.ui.skipToContent)}</a>

<header class="site-header">
    <div class="header-inner">
        <a class="site-brand" href="${basePath}index.html">
            ${renderLogoSvg("brand-logo", 26)}
            <span class="brand-name">Braiter</span>
            <span class="brand-ver">v${escapeHtml(SITE_META.version)}</span>
        </a>

        <nav class="site-nav" aria-label="${escapeHtml(enDict.ui.navAriaLabel)}" data-i18n-aria="ui.navAriaLabel">
            <a href="${basePath}index.html"${page === "home" ? ' aria-current="page"' : ""} data-i18n="ui.navHome">${escapeHtml(enDict.ui.navHome)}</a>
            <a href="${basePath}lessons/quickstart.html"${activeChapter?.id === "quickstart" ? ' aria-current="page"' : ""} data-i18n="ui.navQuickstart">${escapeHtml(enDict.ui.navQuickstart)}</a>
            <a href="${basePath}lessons/syntax.html"${activeChapter?.id === "syntax" ? ' aria-current="page"' : ""} data-i18n="ui.navSyntax">${escapeHtml(enDict.ui.navSyntax)}</a>
            <a href="${basePath}lessons/stdlib-concurrency.html"${activeChapter?.id === "stdlib-concurrency" ? ' aria-current="page"' : ""} data-i18n="ui.navStdlib">${escapeHtml(enDict.ui.navStdlib)}</a>
            <a href="${basePath}lessons/cli.html"${activeChapter?.id === "cli" ? ' aria-current="page"' : ""} data-i18n="ui.navCli">${escapeHtml(enDict.ui.navCli)}</a>
            <a href="${GITHUB_URL}" target="_blank" rel="noopener" data-i18n="ui.navGithub">${escapeHtml(enDict.ui.navGithub)}</a>
        </nav>

        <div class="header-tools">
            <div class="search-wrap" role="search">
                <label for="site-search" class="sr-only" data-i18n="ui.searchLabel">${escapeHtml(enDict.ui.searchLabel)}</label>
                <input id="site-search" class="search-input" type="search" placeholder="${escapeHtml(enDict.ui.searchPlaceholder)}" data-i18n-placeholder="ui.searchPlaceholder" autocomplete="off" aria-controls="search-dropdown" aria-expanded="false">
                <ul id="search-dropdown" class="search-dropdown" hidden></ul>
            </div>
            <label for="lang-select" class="sr-only" data-i18n="ui.langLabel">${escapeHtml(enDict.ui.langLabel)}</label>
            <select id="lang-select" class="lang-select" aria-label="${escapeHtml(enDict.ui.langLabel)}" data-i18n-aria="ui.langLabel">
${langOptionsHtml}
            </select>
            <button type="button" id="theme-toggle" class="theme-btn" aria-label="${escapeHtml(enDict.ui.themeLabel)}" data-i18n-aria="ui.themeLabel">Dark</button>
        </div>
    </div>
</header>

${mainContent}

<footer class="site-footer">
    <div class="footer-inner">
        <div class="footer-brand">
            ${renderLogoSvg("footer-logo", 22)}
            <strong>Braiter</strong>
            <span class="brand-ver">v${escapeHtml(SITE_META.version)}</span>
        </div>
        <p class="footer-links">
            <a href="${basePath}lessons/quickstart.html" data-i18n="ui.navQuickstart">${escapeHtml(enDict.ui.navQuickstart)}</a> ·
            <a href="${basePath}lessons/syntax.html" data-i18n="ui.navSyntax">${escapeHtml(enDict.ui.navSyntax)}</a> ·
            <a href="${basePath}lessons/stdlib-concurrency.html" data-i18n="ui.navStdlib">${escapeHtml(enDict.ui.navStdlib)}</a> ·
            <a href="${basePath}lessons/cli.html" data-i18n="ui.navCli">${escapeHtml(enDict.ui.navCli)}</a> ·
            <a href="${RELEASES_URL}" target="_blank" rel="noopener" data-i18n="ui.footerReleases">${escapeHtml(enDict.ui.footerReleases)}</a> ·
            <a href="${GITHUB_URL}" target="_blank" rel="noopener" data-i18n="ui.navGithub">${escapeHtml(enDict.ui.navGithub)}</a>
        </p>
        <p class="footer-meta" data-i18n="ui.footerMeta">${escapeHtml(enDict.ui.footerMeta)}</p>
    </div>
</footer>

<div id="copy-toast" class="copy-toast" role="status" aria-live="polite" hidden></div>
</body>
</html>`;
}

function renderTable(chapterId: string, tbl: LessonTable, tblIdx: number): string {
  const cd = getChapterDict(chapterId);
  const tDict = cd.tables[tblIdx];
  const headCells = tbl.headers
    .map((_, hi) => `                    <th data-i18n="chapters.${escapeHtml(chapterId)}.tables.${tblIdx}.headers.${hi}">${escapeHtml(tDict.headers[hi])}</th>`)
    .join("\n");
  const bodyRows = tbl.rows
    .map((row, ri) => {
      const cells = row
        .map((cell, ci) =>
          ci === 0
            ? `                    <td><code>${escapeHtml(cell)}</code></td>`
            : `                    <td data-i18n="chapters.${escapeHtml(chapterId)}.tables.${tblIdx}.rows.${ri}.${ci - 1}">${escapeHtml(tDict.rows[ri][ci - 1])}</td>`,
        )
        .join("\n");
      return `                <tr>\n${cells}\n                </tr>`;
    })
    .join("\n");
  return `    <section class="lesson-section">
        <div class="table-wrap">
            <table class="simple-table">
                <caption data-i18n="chapters.${escapeHtml(chapterId)}.tables.${tblIdx}.caption">${escapeHtml(tDict.caption)}</caption>
                <thead>
                    <tr>
${headCells}
                    </tr>
                </thead>
                <tbody>
${bodyRows}
                </tbody>
            </table>
        </div>
    </section>`;
}

export function renderHomePage(basePath = "./"): string {
  const sampleCode = HERO_DEMOS[0]?.code ?? `<!DOCTYPE app.windows>\nprint("Hello, Braiter!")`;
  const sampleFile = HERO_DEMOS[0]?.filename ?? "hello.bag";

  const releaseItems = RELEASES.map(
    (r, idx) => `        <li class="release-card">
            <div class="release-head">
                <span class="version-pill">v${escapeHtml(r.version)}</span>
                <time datetime="${escapeHtml(r.date)}">${escapeHtml(r.date)}</time>
            </div>
            <p data-i18n="releases.${idx}.summary">${escapeHtml(enDict.releases[idx].summary)}</p>
        </li>`,
  ).join("\n");

  const benchRows = BENCHMARKS.map(
    (b, idx) => `                    <tr${b.highlight ? ' class="is-braiter"' : ""}>
                        <td data-i18n="benchmarks.${idx}.runtime">${escapeHtml(enDict.benchmarks[idx].runtime)}</td>
                        <td class="num">${b.primes}</td>
                        <td class="num">${b.float}</td>
                        <td class="num">${b.arc}</td>
                        <td class="num"><strong>${b.total}</strong></td>
                    </tr>`,
  ).join("\n");

  const sortRows = SORT_BENCHMARKS.map(
    (s, idx) => `                    <tr${s.highlight ? ' class="is-braiter"' : ""}>
                        <td data-i18n="sortBenchmarks.${idx}.impl">${escapeHtml(enDict.sortBenchmarks[idx].impl)}</td>
                        <td class="num" data-i18n="sortBenchmarks.${idx}.mem">${escapeHtml(enDict.sortBenchmarks[idx].mem)}</td>
                        <td class="num" data-i18n="sortBenchmarks.${idx}.time">${escapeHtml(enDict.sortBenchmarks[idx].time)}</td>
                    </tr>`,
  ).join("\n");

  const chapterItems = CHAPTERS.map((ch) => {
    const cd = getChapterDict(ch.id);
    const gKey = getGroupKey(ch.group);
    return `        <li>
            <a class="chapter-card" href="${basePath}lessons/${escapeHtml(ch.id)}.html">
                <div class="chapter-card-top">
                    <span class="chapter-num">${escapeHtml(ch.num)}</span>
                    <span class="chapter-group" data-i18n="groups.${escapeHtml(gKey)}">${escapeHtml(getGroupLabel(gKey))}</span>
                </div>
                <strong class="chapter-title" data-i18n="chapters.${escapeHtml(ch.id)}.title">${escapeHtml(cd.title)}</strong>
                <span class="chapter-summary" data-i18n="chapters.${escapeHtml(ch.id)}.summary">${escapeHtml(cd.summary)}</span>
            </a>
        </li>`;
  }).join("\n");

  const h = enDict.home;
  const bodyHtml = `<section class="hero-band" aria-labelledby="intro-heading">
    <div class="hero-copy">
        <div class="hero-badge">
            ${renderLogoSvg("hero-logo", 20)}
            <span>Braiter</span>
            <span class="hero-badge-ver">v${escapeHtml(SITE_META.version)}</span>
            <span class="hero-badge-ext">.bag</span>
        </div>
        <h1 id="intro-heading" data-i18n="home.heroTitle">${escapeHtml(h.heroTitle)}</h1>
        <p class="hero-lead" data-i18n="meta.tagline">${escapeHtml(enDict.meta.tagline)}</p>
        <p class="hero-desc" data-i18n="home.heroDesc">${escapeHtml(h.heroDesc)}</p>
        <div class="hero-actions">
            <a class="btn-primary" href="${basePath}lessons/quickstart.html" data-i18n="home.heroLinkQuickstart">${escapeHtml(h.heroLinkQuickstart)}</a>
            <a class="btn-secondary" href="${basePath}lessons/syntax.html" data-i18n="home.heroLinkSyntax">${escapeHtml(h.heroLinkSyntax)}</a>
            <a class="btn-ghost" href="${basePath}lessons/stdlib-concurrency.html" data-i18n="home.heroLinkStdlib">${escapeHtml(h.heroLinkStdlib)}</a>
            <a class="btn-ghost" href="${GITHUB_URL}" target="_blank" rel="noopener" data-i18n="home.heroLinkSource">${escapeHtml(h.heroLinkSource)}</a>
        </div>
        <div class="install-pill">
            <span class="install-prompt" aria-hidden="true">&gt;</span>
            <code id="hero-install-cmd">winget install braiter</code>
            <button type="button" class="copy-btn install-copy" data-copy-target="hero-install-cmd" data-i18n="ui.copyBtn">${escapeHtml(enDict.ui.copyBtn)}</button>
        </div>
    </div>
    <div class="hero-code-card">
        <div class="code-head">
            <span class="window-dots" aria-hidden="true"><i></i><i></i><i></i></span>
            <span class="code-label">${escapeHtml(sampleFile)}</span>
            <button type="button" class="copy-btn" data-copy-target="hero-sample-code" data-i18n="ui.copyBtn">${escapeHtml(enDict.ui.copyBtn)}</button>
        </div>
        <pre><code id="hero-sample-code">${highlightCode(sampleCode, "zg")}</code></pre>
    </div>
</section>

<div class="home-columns">
    <div class="home-main">
        <section class="doc-section" aria-labelledby="features-heading">
            <h2 id="features-heading" data-i18n="home.featuresTitle">${escapeHtml(h.featuresTitle)}</h2>
            <dl class="feature-grid">
                <div class="feature-card accent-cyan">
                    <dt data-i18n="home.feat1Term">${escapeHtml(h.feat1Term)}</dt>
                    <dd data-i18n="home.feat1Def">${escapeHtml(h.feat1Def)}</dd>
                </div>
                <div class="feature-card accent-amber">
                    <dt data-i18n="home.feat2Term">${escapeHtml(h.feat2Term)}</dt>
                    <dd data-i18n="home.feat2Def">${escapeHtml(h.feat2Def)}</dd>
                </div>
                <div class="feature-card accent-cyan">
                    <dt data-i18n="home.feat3Term">${escapeHtml(h.feat3Term)}</dt>
                    <dd data-i18n="home.feat3Def">${escapeHtml(h.feat3Def)}</dd>
                </div>
                <div class="feature-card accent-amber">
                    <dt data-i18n="home.feat4Term">${escapeHtml(h.feat4Term)}</dt>
                    <dd data-i18n="home.feat4Def">${escapeHtml(h.feat4Def)}</dd>
                </div>
            </dl>
        </section>

        <section class="doc-section" aria-labelledby="news-heading">
            <h2 id="news-heading" data-i18n="home.newsTitle">${escapeHtml(h.newsTitle)}</h2>
            <ul class="news-list">
${releaseItems}
            </ul>
        </section>

        <section class="doc-section" aria-labelledby="bench-heading">
            <h2 id="bench-heading" data-i18n="home.benchTitle">${escapeHtml(h.benchTitle)}</h2>
            <p class="muted-note" data-i18n="home.benchEnvNote">${escapeHtml(h.benchEnvNote)}</p>

            <h3 data-i18n="home.bench1Title">${escapeHtml(h.bench1Title)}</h3>
            <div class="table-wrap">
                <table class="simple-table">
                    <thead>
                        <tr>
                            <th data-i18n="home.bench1Headers.0">${escapeHtml(h.bench1Headers[0])}</th>
                            <th class="num" data-i18n="home.bench1Headers.1">${escapeHtml(h.bench1Headers[1])}</th>
                            <th class="num" data-i18n="home.bench1Headers.2">${escapeHtml(h.bench1Headers[2])}</th>
                            <th class="num" data-i18n="home.bench1Headers.3">${escapeHtml(h.bench1Headers[3])}</th>
                            <th class="num" data-i18n="home.bench1Headers.4">${escapeHtml(h.bench1Headers[4])}</th>
                        </tr>
                    </thead>
                    <tbody>
${benchRows}
                    </tbody>
                </table>
            </div>

            <h3 data-i18n="home.bench2Title">${escapeHtml(h.bench2Title)}</h3>
            <div class="table-wrap">
                <table class="simple-table">
                    <thead>
                        <tr>
                            <th data-i18n="home.bench2Headers.0">${escapeHtml(h.bench2Headers[0])}</th>
                            <th class="num" data-i18n="home.bench2Headers.1">${escapeHtml(h.bench2Headers[1])}</th>
                            <th class="num" data-i18n="home.bench2Headers.2">${escapeHtml(h.bench2Headers[2])}</th>
                        </tr>
                    </thead>
                    <tbody>
${sortRows}
                    </tbody>
                </table>
            </div>
            <p class="sha-note"><span data-i18n="home.fixedPointLabel">${escapeHtml(h.fixedPointLabel)}</span><code>${escapeHtml(SITE_META.fixedPointSha)}</code></p>
        </section>

        <section class="doc-section" aria-labelledby="manual-heading">
            <h2 id="manual-heading" data-i18n="home.manualTitle">${escapeHtml(h.manualTitle)}</h2>
            <ul class="manual-grid">
${chapterItems}
            </ul>
        </section>
    </div>

    <aside class="home-aside" aria-label="${escapeHtml(h.asideAriaLabel)}" data-i18n-aria="home.asideAriaLabel">
        <div class="aside-box aside-highlight">
            <h2 data-i18n="home.asideVersionTitle">${escapeHtml(h.asideVersionTitle)}</h2>
            <div class="aside-version-row">
                ${renderLogoSvg("aside-logo", 34)}
                <div>
                    <p class="aside-version"><strong>Braiter ${escapeHtml(SITE_META.version)}</strong></p>
                    <span class="aside-sub">Windows x64 · Zero Toolchain</span>
                </div>
            </div>
            <ul class="aside-list">
                <li data-i18n="home.asideSelfhost">${escapeHtml(h.asideSelfhost)}</li>
                <li data-i18n="home.asideTests">${escapeHtml(h.asideTests)}</li>
                <li data-i18n="home.asideFuzz">${escapeHtml(h.asideFuzz)}</li>
                <li data-i18n="home.asideInstaller">${escapeHtml(h.asideInstaller)}</li>
            </ul>
        </div>

        <div class="aside-box">
            <h2 data-i18n="home.asideLinksTitle">${escapeHtml(h.asideLinksTitle)}</h2>
            <ul class="aside-list">
                <li><a href="${basePath}lessons/quickstart.html" data-i18n-prefix="chapters.quickstart.title" data-i18n-prefix-text="01. ">01. ${escapeHtml(getChapterDict("quickstart").title)}</a></li>
                <li><a href="${basePath}lessons/containers-text.html" data-i18n-prefix="chapters.containers-text.title" data-i18n-prefix-text="03. ">03. ${escapeHtml(getChapterDict("containers-text").title)}</a></li>
                <li><a href="${basePath}lessons/stdlib-concurrency.html" data-i18n-prefix="chapters.stdlib-concurrency.title" data-i18n-prefix-text="05. ">05. ${escapeHtml(getChapterDict("stdlib-concurrency").title)}</a></li>
                <li><a href="${basePath}lessons/math-science.html" data-i18n-prefix="chapters.math-science.title" data-i18n-prefix-text="06. ">06. ${escapeHtml(getChapterDict("math-science").title)}</a></li>
                <li><a href="${basePath}lessons/cli.html" data-i18n-prefix="chapters.cli.title" data-i18n-prefix-text="12. ">12. ${escapeHtml(getChapterDict("cli").title)}</a></li>
                <li><a href="${RELEASES_URL}" target="_blank" rel="noopener" data-i18n="home.asideLinkReleases">${escapeHtml(h.asideLinkReleases)}</a></li>
                <li data-i18n="home.asideLinkWinget">${escapeHtml(h.asideLinkWinget)}</li>
            </ul>
        </div>

        <div class="aside-box">
            <h2 data-i18n="home.asideTargetsTitle">${escapeHtml(h.asideTargetsTitle)}</h2>
            <ul class="aside-list target-list">
                <li><code>&lt;!DOCTYPE app.windows&gt;</code><span data-i18n="home.asideTargetWin">${escapeHtml(h.asideTargetWin)}</span></li>
                <li><code>&lt;!DOCTYPE app.linux&gt;</code><span data-i18n="home.asideTargetLinux">${escapeHtml(h.asideTargetLinux)}</span></li>
                <li><code>&lt;!DOCTYPE web&gt;</code><span data-i18n="home.asideTargetWeb">${escapeHtml(h.asideTargetWeb)}</span></li>
                <li><code>&lt;!DOCTYPE script&gt;</code><span data-i18n="home.asideTargetscript">${escapeHtml(h.asideTargetscript)}</span></li>
            </ul>
        </div>

        <div class="aside-box">
            <h2 data-i18n="home.asideExtTitle">${escapeHtml(h.asideExtTitle)}</h2>
            <ul class="aside-list target-list">
                <li><code>ext math</code><span data-i18n="home.asideExtMath">${escapeHtml(h.asideExtMath)}</span></li>
                <li><code>ext window</code><span data-i18n="home.asideExtWindow">${escapeHtml(h.asideExtWindow)}</span></li>
                <li><code>ext game</code><span data-i18n="home.asideExtGame">${escapeHtml(h.asideExtGame)}</span></li>
                <li><code>ext ffi</code><span data-i18n="home.asideExtFfi">${escapeHtml(h.asideExtFfi)}</span></li>
            </ul>
        </div>
    </aside>
</div>`;

  return renderLayout({
    page: "home",
    pageTitle: enDict.meta.siteTitleHome,
    basePath,
    bodyHtml,
  });
}

export function renderLessonPage(chapterIndex: number, basePath = "../"): string {
  const ch = CHAPTERS[chapterIndex];
  const cd = getChapterDict(ch.id);
  const gKey = getGroupKey(ch.group);
  const prevChapter = chapterIndex > 0 ? CHAPTERS[chapterIndex - 1] : null;
  const nextChapter = chapterIndex < CHAPTERS.length - 1 ? CHAPTERS[chapterIndex + 1] : null;

  const goalsHtml =
    ch.goals.length > 0
      ? `    <div class="note-box">
        <p><strong data-i18n="ui.chapterGoals">${escapeHtml(enDict.ui.chapterGoals)}</strong></p>
        <ul>
${ch.goals.map((_, gi) => `            <li data-i18n="chapters.${escapeHtml(ch.id)}.goals.${gi}">${escapeHtml(cd.goals[gi])}</li>`).join("\n")}
        </ul>
    </div>`
      : "";

  const sectionsHtml = ch.sections
    .map((sec, sIdx) => {
      const sd = cd.sections[sIdx];
      let codeHtml = "";
      if (sec.code) {
        const lang = sec.codeLang ?? "zg";
        const codeId = `lesson-code-${ch.id}-${sIdx}`;
        const fileLabel = lang === "zg" ? `${ch.id}_${sIdx + 1}.bag` : enDict.ui.codeLabelShell;
        codeHtml = `        <div class="code-block">
            <div class="code-head">
                <span class="code-label">${escapeHtml(fileLabel)}</span>
                <button type="button" class="copy-btn" data-copy-target="${escapeHtml(codeId)}" data-i18n="ui.copyBtn">${escapeHtml(enDict.ui.copyBtn)}</button>
            </div>
            <pre><code id="${escapeHtml(codeId)}">${highlightCode(sec.code, lang)}</code></pre>
        </div>`;
      }
      return `    <section class="lesson-section">
        <h2 data-i18n="chapters.${escapeHtml(ch.id)}.sections.${sIdx}.heading">${escapeHtml(sd.heading)}</h2>
        <p data-i18n="chapters.${escapeHtml(ch.id)}.sections.${sIdx}.body">${escapeHtml(sd.body)}</p>
${codeHtml}
    </section>`;
    })
    .join("\n");

  const allTables: LessonTable[] = [];
  if (ch.table) allTables.push(ch.table);
  if (ch.tables) allTables.push(...ch.tables);
  const tablesHtml = allTables.map((tbl, tIdx) => renderTable(ch.id, tbl, tIdx)).join("\n");

  const prevLink = prevChapter
    ? `<a class="pager-card pager-prev" href="${basePath}lessons/${escapeHtml(prevChapter.id)}.html" data-i18n-prefix="chapters.${escapeHtml(prevChapter.id)}.title" data-i18n-prefix-text="« ${escapeHtml(prevChapter.num)}. ">« ${escapeHtml(prevChapter.num)}. ${escapeHtml(getChapterDict(prevChapter.id).title)}</a>`
    : "<span></span>";

  const nextLink = nextChapter
    ? `<a class="pager-card pager-next" href="${basePath}lessons/${escapeHtml(nextChapter.id)}.html" data-i18n-prefix="chapters.${escapeHtml(nextChapter.id)}.title" data-i18n-prefix-text="${escapeHtml(nextChapter.num)}. " data-i18n-suffix-text=" »">${escapeHtml(nextChapter.num)}. ${escapeHtml(getChapterDict(nextChapter.id).title)} »</a>`
    : `<a class="pager-card pager-next" href="${basePath}index.html" data-i18n="ui.backHome">${escapeHtml(enDict.ui.backHome)}</a>`;

  const bodyHtml = `<article class="doc-article">
    <p class="breadcrumb"><a href="${basePath}index.html" data-i18n="ui.navHome">${escapeHtml(enDict.ui.navHome)}</a> / <span data-i18n="groups.${escapeHtml(gKey)}">${escapeHtml(getGroupLabel(gKey))}</span> / <span data-i18n="ui.breadcrumbChapterPrefix">${escapeHtml(enDict.ui.breadcrumbChapterPrefix)}</span>${escapeHtml(ch.num)}<span data-i18n="ui.breadcrumbChapterSuffix">${escapeHtml(enDict.ui.breadcrumbChapterSuffix)}</span></p>
    <h1 data-i18n-prefix="chapters.${escapeHtml(ch.id)}.title" data-i18n-prefix-text="${escapeHtml(ch.num)}. ">${escapeHtml(ch.num)}. ${escapeHtml(cd.title)}</h1>
    <p class="doc-lead" data-i18n="chapters.${escapeHtml(ch.id)}.summary">${escapeHtml(cd.summary)}</p>
${goalsHtml}
${sectionsHtml}
${tablesHtml}
    <nav class="doc-pager" aria-label="${escapeHtml(enDict.ui.pagerAriaLabel)}" data-i18n-aria="ui.pagerAriaLabel">
        ${prevLink}
        ${nextLink}
    </nav>
</article>`;

  return renderLayout({
    page: "lesson",
    pageTitle: `${ch.num}. ${cd.title} — ${enDict.meta.siteTitleLessonSuffix}`,
    basePath,
    activeChapter: ch,
    bodyHtml,
  });
}

export function renderNotFoundPage(basePath = "/"): string {
  const bodyHtml = `<article class="doc-article">
    <h1 data-i18n="ui.notFoundTitle">${escapeHtml(enDict.ui.notFoundTitle)}</h1>
    <p data-i18n="ui.notFoundBody">${escapeHtml(enDict.ui.notFoundBody)}</p>
    <p><a class="btn-primary" href="${basePath}index.html" data-i18n="ui.notFoundHome">${escapeHtml(enDict.ui.notFoundHome)}</a> <a class="btn-secondary" href="${basePath}lessons/quickstart.html" data-i18n="ui.notFoundStart">${escapeHtml(enDict.ui.notFoundStart)}</a></p>
</article>`;

  return renderLayout({
    page: "not-found",
    pageTitle: enDict.meta.siteTitleNotFound,
    basePath,
    bodyHtml,
  });
}
