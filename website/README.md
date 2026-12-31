# Braiter Official Documentation Website

Classic minimal static documentation website for **Braiter `v1.0.0`** (inspired by `php.net` and `w3.org/Style/CSS`).

- **Default Language**: English (`en`)
- **Supported Languages (8)**: `en`, `zh_tw` (繁體中文), `zh_cn` (简体中文), `ja` (日本語), `es` (Español), `ar` (العربية, RTL), `ko` (한국어), `ru` (Русский)
- **URL Parameter**: append `?lang=<code>`, e.g. `https://tafei69.github.io/braiter/?lang=zh_tw`

## Build & Local Preview (Bun)

```powershell
bun run build.ts
bun run server.ts
```

`build.ts` validates 100% key and array parity across all 8 translation files under `assets/i18n/` before generating `index.html` and the 12 chapter pages in `lessons/`.
