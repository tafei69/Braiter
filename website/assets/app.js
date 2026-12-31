// Braiter Documentation — minimal client behavior (i18n ?lang=, RTL, theme, inline search, copy)

(() => {
  "use strict";

  const SUPPORTED_LANGS = new Set(["en", "zh_tw", "zh_cn", "ja", "es", "ar", "ko", "ru"]);

  function normalizeLang(raw) {
    if (!raw) return "en";
    const s = String(raw).trim().toLowerCase().replace(/-/g, "_");
    if (s === "zh_tw" || s === "zh_hant" || s === "zh_hk" || s === "zh_mo") return "zh_tw";
    if (s === "zh_cn" || s === "zh_hans" || s === "zh_sg" || s === "zh") return "zh_cn";
    if (SUPPORTED_LANGS.has(s)) return s;
    const base = s.split("_")[0];
    if (SUPPORTED_LANGS.has(base)) return base;
    return "en";
  }

  function getInitialLang() {
    try {
      const p = new URLSearchParams(window.location.search).get("lang");
      if (p) return normalizeLang(p);
    } catch (_) {}
    return "en";
  }

  function getByPath(obj, path) {
    const parts = path.split(".");
    let cur = obj;
    for (const part of parts) {
      if (cur == null || typeof cur !== "object") return undefined;
      cur = cur[part];
    }
    return cur;
  }

  const basePath = typeof window.__BRAITER_BASE__ === "string" ? window.__BRAITER_BASE__ : "./";
  const pageInfo = window.__BRAITER_PAGE__ || { page: "home" };
  const chapterMeta = Array.isArray(window.__BRAITER_CHAPTER_META__) ? window.__BRAITER_CHAPTER_META__ : [];
  const langSelect = document.getElementById("lang-select");
  const i18nCache = new Map();

  let activeLang = getInitialLang();
  let activeDict = null;

  // 1. Dark / light mode toggle
  const metaScheme = document.querySelector('meta[name="color-scheme"]');
  const themeBtn = document.getElementById("theme-toggle");
  const systemDark = () => window.matchMedia("(prefers-color-scheme: dark)").matches;

  function renderedScheme() {
    const val = metaScheme ? metaScheme.content : "light dark";
    if (val === "light" || val === "dark") return val;
    return systemDark() ? "dark" : "light";
  }

  function updateThemeLabel() {
    if (!themeBtn) return;
    const isDark = renderedScheme() === "dark";
    if (activeDict && activeDict.ui) {
      themeBtn.textContent = isDark ? activeDict.ui.themeToLight : activeDict.ui.themeToDark;
    } else {
      themeBtn.textContent = isDark ? "Light" : "Dark";
    }
  }

  if (themeBtn && metaScheme) {
    updateThemeLabel();
    themeBtn.addEventListener("click", () => {
      const target = renderedScheme() === "dark" ? "light" : "dark";
      const sys = systemDark() ? "dark" : "light";
      try {
        if (target === sys) {
          localStorage.removeItem("color-scheme");
          metaScheme.content = "light dark";
        } else {
          localStorage.setItem("color-scheme", target);
          metaScheme.content = target;
        }
      } catch (_) {
        metaScheme.content = target;
      }
      updateThemeLabel();
    });
    window.addEventListener("storage", (e) => {
      if (e.key === "color-scheme") {
        try {
          const saved = localStorage.getItem("color-scheme");
          metaScheme.content = saved === "light" || saved === "dark" ? saved : "light dark";
        } catch (_) {}
        updateThemeLabel();
      }
    });
  }

  // 2. Inline header search dropdown with keyboard navigation
  const searchInput = document.getElementById("site-search");
  const searchList = document.getElementById("search-dropdown");
  let selectedIdx = -1;

  function withLangParam(url, lang) {
    if (!url || /^[a-z]+:/i.test(url) || url.startsWith("#")) return url;
    try {
      const qIdx = url.indexOf("?");
      const hIdx = url.indexOf("#");
      const hash = hIdx >= 0 ? url.slice(hIdx) : "";
      const beforeHash = hIdx >= 0 ? url.slice(0, hIdx) : url;
      const pathPart = qIdx >= 0 ? beforeHash.slice(0, qIdx) : beforeHash;
      const qs = qIdx >= 0 ? beforeHash.slice(qIdx + 1) : "";
      const params = new URLSearchParams(qs);
      if (lang === "en") params.delete("lang");
      else params.set("lang", lang);
      const queryStr = params.toString();
      return pathPart + (queryStr ? "?" + queryStr : "") + hash;
    } catch (_) {
      return url;
    }
  }

  function closeSearch() {
    if (!searchList || !searchInput) return;
    searchList.hidden = true;
    selectedIdx = -1;
    searchInput.setAttribute("aria-expanded", "false");
  }

  function updateSearchSelection() {
    if (!searchList) return;
    const links = searchList.querySelectorAll("a");
    links.forEach((a, i) => {
      a.classList.toggle("is-selected", i === selectedIdx);
    });
    if (selectedIdx >= 0 && links[selectedIdx]) {
      links[selectedIdx].scrollIntoView({ block: "nearest" });
    }
  }

  function renderSearch(query) {
    if (!searchList || !searchInput) return;
    const searchIndex = Array.isArray(window.__BRAITER_SEARCH__) ? window.__BRAITER_SEARCH__ : [];
    const q = query.trim().toLowerCase();
    const matches = q
      ? searchIndex.filter((it) => `${it.title} ${it.summary} ${it.group}`.toLowerCase().includes(q))
      : searchIndex.slice(0, 8);
    searchList.innerHTML = "";
    selectedIdx = -1;
    if (!matches.length) {
      const li = document.createElement("li");
      li.className = "search-empty";
      li.textContent = (activeDict && activeDict.ui && activeDict.ui.searchEmpty) || "No matching documentation entries found.";
      searchList.appendChild(li);
    } else {
      matches.forEach((it) => {
        const li = document.createElement("li");
        const a = document.createElement("a");
        a.href = withLangParam(it.url, activeLang);
        a.textContent = it.title;
        const sm = document.createElement("small");
        sm.textContent = `${it.group} — ${it.summary}`;
        a.appendChild(sm);
        li.appendChild(a);
        searchList.appendChild(li);
      });
    }
    searchList.hidden = false;
    searchInput.setAttribute("aria-expanded", "true");
  }

  if (searchInput && searchList) {
    searchInput.addEventListener("focus", () => renderSearch(searchInput.value));
    searchInput.addEventListener("input", () => renderSearch(searchInput.value));
    searchInput.addEventListener("keydown", (e) => {
      const links = searchList.querySelectorAll("a");
      if (e.key === "Escape") {
        closeSearch();
        searchInput.blur();
      } else if (e.key === "ArrowDown" && !searchList.hidden && links.length) {
        e.preventDefault();
        selectedIdx = (selectedIdx + 1) % links.length;
        updateSearchSelection();
      } else if (e.key === "ArrowUp" && !searchList.hidden && links.length) {
        e.preventDefault();
        selectedIdx = selectedIdx <= 0 ? links.length - 1 : selectedIdx - 1;
        updateSearchSelection();
      } else if (e.key === "Enter" && !searchList.hidden && selectedIdx >= 0 && links[selectedIdx]) {
        e.preventDefault();
        window.location.href = links[selectedIdx].href;
      }
    });
    document.addEventListener("click", (e) => {
      if (!searchInput.contains(e.target) && !searchList.contains(e.target)) {
        closeSearch();
      }
    });
    window.addEventListener("keydown", (e) => {
      if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "k") {
        e.preventDefault();
        searchInput.focus();
        renderSearch(searchInput.value);
      }
    });
  }

  // 3. Copy code buttons (inline feedback + toast)
  const toast = document.getElementById("copy-toast");
  let toastTimer = null;
  function showToast(msg) {
    if (!toast) return;
    toast.textContent = msg;
    toast.hidden = false;
    clearTimeout(toastTimer);
    toastTimer = setTimeout(() => { toast.hidden = true; }, 1600);
  }

  document.querySelectorAll("[data-copy-target]").forEach((btn) => {
    btn.addEventListener("click", async () => {
      const id = btn.getAttribute("data-copy-target");
      const el = id ? document.getElementById(id) : null;
      if (!el) return;
      const okMsg = (activeDict && activeDict.ui && activeDict.ui.copyOk) || "Copied";
      const failMsg = (activeDict && activeDict.ui && activeDict.ui.copyFail) || "Copy failed; select manually";
      const origText = (activeDict && activeDict.ui && activeDict.ui.copyBtn) || btn.textContent;
      try {
        await navigator.clipboard.writeText(el.innerText);
        btn.textContent = okMsg;
        showToast(okMsg);
        setTimeout(() => {
          btn.textContent = (activeDict && activeDict.ui && activeDict.ui.copyBtn) || origText;
        }, 1400);
      } catch (_) {
        showToast(failMsg);
      }
    });
  });

  // 4. Dynamic i18n (?lang=en|zh_tw|zh_cn|ja|es|ar|ko|ru)
  function rewriteInternalLinks(lang) {
    document.querySelectorAll("a[href]").forEach((a) => {
      const raw = a.getAttribute("href");
      if (!raw || /^[a-z]+:/i.test(raw) || raw.startsWith("#")) return;
      if (!raw.includes(".html")) return;
      a.setAttribute("href", withLangParam(raw, lang));
    });
  }

  function rebuildSearchIndex(dict, lang) {
    if (!dict || !dict.chapters) return;
    const items = [];
    for (const cm of chapterMeta) {
      const ch = dict.chapters[cm.id];
      if (!ch) continue;
      const groupName = (dict.groups && dict.groups[cm.groupKey]) || cm.groupKey;
      items.push({
        title: `${cm.num}. ${ch.title}`,
        summary: ch.summary,
        url: withLangParam(`${basePath}lessons/${cm.id}.html`, lang),
        group: groupName,
      });
    }
    window.__BRAITER_SEARCH__ = items;
  }

  function applyDict(dict, lang) {
    activeLang = lang;
    activeDict = dict;

    document.documentElement.lang = dict.htmlLang || lang;
    document.documentElement.dir = dict.dir === "rtl" ? "rtl" : "ltr";

    if (langSelect && langSelect.value !== lang) {
      langSelect.value = lang;
    }

    document.querySelectorAll("[data-i18n]").forEach((el) => {
      const key = el.getAttribute("data-i18n");
      const val = getByPath(dict, key);
      if (typeof val === "string") {
        el.textContent = val;
      }
    });

    document.querySelectorAll("[data-i18n-placeholder]").forEach((el) => {
      const key = el.getAttribute("data-i18n-placeholder");
      const val = getByPath(dict, key);
      if (typeof val === "string") {
        el.setAttribute("placeholder", val);
      }
    });

    document.querySelectorAll("[data-i18n-aria]").forEach((el) => {
      const key = el.getAttribute("data-i18n-aria");
      const val = getByPath(dict, key);
      if (typeof val === "string") {
        el.setAttribute("aria-label", val);
      }
    });

    document.querySelectorAll("[data-i18n-prefix]").forEach((el) => {
      const key = el.getAttribute("data-i18n-prefix");
      const prefix = el.getAttribute("data-i18n-prefix-text") || "";
      const suffix = el.getAttribute("data-i18n-suffix-text") || "";
      const val = getByPath(dict, key);
      if (typeof val === "string") {
        el.textContent = prefix + val + suffix;
      }
    });

    document.querySelectorAll("[data-i18n-wrap]").forEach((el) => {
      const key = el.getAttribute("data-i18n-wrap");
      const pKey = el.getAttribute("data-i18n-wrap-prefix");
      const sKey = el.getAttribute("data-i18n-wrap-suffix");
      const val = getByPath(dict, key);
      if (typeof val === "string") {
        const pre = pKey ? (getByPath(dict, pKey) || "") : "";
        const suf = sKey ? (getByPath(dict, sKey) || "") : "";
        el.textContent = pre + val + suf;
      }
    });

    if (pageInfo.page === "home" && dict.meta && dict.meta.siteTitleHome) {
      document.title = dict.meta.siteTitleHome;
    } else if (pageInfo.page === "lesson" && pageInfo.chapterId && dict.chapters && dict.chapters[pageInfo.chapterId]) {
      const ch = dict.chapters[pageInfo.chapterId];
      const suffix = (dict.meta && dict.meta.siteTitleLessonSuffix) || "Braiter Docs";
      document.title = `${pageInfo.chapterNum}. ${ch.title} — ${suffix}`;
    } else if (pageInfo.page === "not-found" && dict.meta && dict.meta.siteTitleNotFound) {
      document.title = dict.meta.siteTitleNotFound;
    }

    const descMeta = document.querySelector('meta[name="description"]');
    if (descMeta && dict.meta && dict.meta.tagline) {
      descMeta.setAttribute("content", dict.meta.tagline);
    }

    updateThemeLabel();
    rebuildSearchIndex(dict, lang);
    rewriteInternalLinks(lang);
    if (searchList && !searchList.hidden && searchInput) {
      renderSearch(searchInput.value);
    }
  }

  async function loadAndApplyLang(lang, updateUrl) {
    const normalized = normalizeLang(lang);
    if (updateUrl) {
      try {
        const url = new URL(window.location.href);
        if (normalized === "en") url.searchParams.delete("lang");
        else url.searchParams.set("lang", normalized);
        window.history.replaceState(null, "", url.pathname + url.search + url.hash);
      } catch (_) {}
    }

    if (i18nCache.has(normalized)) {
      applyDict(i18nCache.get(normalized), normalized);
      return;
    }

    try {
      const res = await fetch(`${basePath}assets/i18n/${normalized}.json`);
      if (!res.ok) return;
      const dict = await res.json();
      i18nCache.set(normalized, dict);
      applyDict(dict, normalized);
    } catch (_) {}
  }

  if (langSelect) {
    langSelect.value = activeLang;
    langSelect.addEventListener("change", () => {
      loadAndApplyLang(langSelect.value, true);
    });
  }

  if (activeLang !== "en") {
    loadAndApplyLang(activeLang, false);
  }
})();
