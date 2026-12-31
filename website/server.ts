import { resolve, sep, extname } from "node:path";
import { buildSite } from "./build.ts";
import { renderNotFoundPage } from "./src/render.ts";

const WEBSITE_DIR = resolve(import.meta.dir);
const HOST = process.env.HOST ?? "127.0.0.1";
const PORT = Number(process.env.PORT ?? 8080);

const BLOCKED_PREFIXES = ["src/", "build.ts", "server.ts", "package.json", "README.md"];

const MIME_TYPES: Record<string, string> = {
  ".html": "text/html; charset=utf-8",
  ".css": "text/css; charset=utf-8",
  ".js": "text/javascript; charset=utf-8",
  ".json": "application/json; charset=utf-8",
  ".svg": "image/svg+xml",
  ".png": "image/png",
  ".ico": "image/x-icon",
};

function isBlockedRelativePath(relPosix: string): boolean {
  const lower = relPosix.toLowerCase();
  if (lower.split("/").some((seg) => seg === "." || seg === ".." || seg.startsWith("."))) {
    return true;
  }
  return BLOCKED_PREFIXES.some((prefix) => {
    const p = prefix.toLowerCase();
    return p.endsWith("/") ? lower.startsWith(p) : lower === p;
  });
}

function notFoundResponse(): Response {
  return new Response(renderNotFoundPage("/"), {
    status: 404,
    headers: { "Content-Type": "text/html; charset=utf-8" },
  });
}

const buildResult = await buildSite();
console.log(`[OK] Generated ${buildResult.pages} HTML documentation pages.`);

const server = Bun.serve({
  hostname: HOST,
  port: PORT,
  async fetch(req) {
    const url = new URL(req.url);
    let pathname: string;
    try {
      pathname = decodeURIComponent(url.pathname);
    } catch {
      return notFoundResponse();
    }

    if (pathname === "/" || pathname === "") {
      pathname = "/index.html";
    } else if (/^\/lessons\/[a-z0-9-]+$/i.test(pathname)) {
      pathname = `${pathname}.html`;
    }

    const rel = pathname.replace(/^\/+/, "");
    if (!rel || isBlockedRelativePath(rel)) {
      return notFoundResponse();
    }

    const fullPath = resolve(WEBSITE_DIR, rel);
    if (fullPath !== WEBSITE_DIR && !fullPath.startsWith(WEBSITE_DIR + sep)) {
      return notFoundResponse();
    }

    const file = Bun.file(fullPath);
    if (!(await file.exists())) {
      return notFoundResponse();
    }

    const ext = extname(fullPath).toLowerCase();
    return new Response(file, {
      headers: {
        "Content-Type": MIME_TYPES[ext] ?? file.type ?? "application/octet-stream",
        "X-Content-Type-Options": "nosniff",
      },
    });
  },
});

console.log(`Zheng docs server running at http://${server.hostname}:${server.port}`);
