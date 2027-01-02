// SPDX-FileCopyrightText: 2026 Machine Ink and akb contributors
// SPDX-License-Identifier: Apache-2.0
/**
 * Concept bodies rendered as React elements. Bundle content is data: markdown-it parses with
 * `html: false` (raw HTML stays text), only a fixed set of elements is produced, no attribute
 * is copied from the source except a checked `href`, alignment as a class and a numeric list
 * start, and nothing is ever set as HTML. Images become links (no remote loads).
 */
import MarkdownIt, { type Token } from "markdown-it";
import { Fragment, type ReactNode, createElement } from "react";
import { href as routes, parseRef } from "./router.ts";

const md = new MarkdownIt({ html: false, linkify: true, typographer: false });

const ALLOWED_TAGS = new Set([
  "p", "h1", "h2", "h3", "h4", "h5", "h6", "ul", "ol", "li", "blockquote", "table", "thead",
  "tbody", "tr", "th", "td", "strong", "em", "s", "code", "pre", "hr", "br", "a",
]);

export interface LinkContext {
  /** Namespace of the concept being rendered. */
  ns: string;
  /** Bundle-relative path of the concept (`components/akb-wasm.md`), for relative links. */
  path?: string;
  /** The concept id for an OKF concept id (path without `.md`), when the bundle is known. */
  idForPath?: (pathId: string) => string | undefined;
}

/** Join a relative link to the directory of `base`; `undefined` if it climbs out of the bundle. */
function joinPath(base: string, rel: string): string | undefined {
  const out = base.split("/").slice(0, -1);
  for (const part of rel.split("/")) {
    if (part === "" || part === ".") continue;
    if (part === "..") {
      if (out.length === 0) return undefined;
      out.pop();
    } else out.push(part);
  }
  return out.join("/");
}

/**
 * The `href` a Markdown link may have, or `undefined` (the link is rendered as text):
 * `http(s)` and `mailto` URLs, in-app routes (`#/…`), `ai-xf://ns/id` and relative links to
 * other concepts (`../specs/okf.md`) as concept routes.
 */
export function safeHref(raw: string, ctx: LinkContext): { href: string; external: boolean } | undefined {
  // No control characters or whitespace anywhere: they hide schemes (`java\tscript:`).
  if (/[\u0000-\u0020\u007f-\u009f]/.test(raw)) return undefined;
  if (raw.startsWith("#/")) return { href: raw, external: false };
  if (raw.startsWith("#") || raw.startsWith("//")) return undefined;
  if (/^ai-xf:\/\//i.test(raw)) {
    const r = parseRef(`ai-xf://${raw.slice("ai-xf://".length)}`, ctx.ns);
    return r ? { href: routes.concept(r.ns, r.id), external: false } : undefined;
  }
  const scheme = /^([a-z][a-z0-9+.-]*):/i.exec(raw)?.[1]?.toLowerCase();
  if (scheme) {
    if (scheme !== "http" && scheme !== "https" && scheme !== "mailto") return undefined;
    try {
      const u = new URL(raw);
      return { href: u.href, external: true };
    } catch {
      return undefined;
    }
  }
  // A relative link to another concept of the bundle.
  let target = raw.split("#")[0]!.split("?")[0]!;
  try {
    target = decodeURIComponent(target);
  } catch {
    return undefined;
  }
  if (!target.endsWith(".md") || target.startsWith("/")) return undefined;
  const pathId = joinPath(ctx.path ?? "", target.slice(0, -".md".length));
  if (!pathId) return undefined;
  const id = ctx.idForPath?.(pathId) ?? pathId;
  return { href: routes.concept(ctx.ns, id), external: false };
}

interface Frame {
  tag: string;
  token: Token | null;
  children: ReactNode[];
}

function alignClass(t: Token): string | undefined {
  const style = String(t.attrGet("style") ?? "");
  const m = /text-align:(left|right|center)/.exec(style);
  return m ? `align-${m[1]}` : undefined;
}

function elementFor(t: Token, children: ReactNode[], key: number, ctx: LinkContext): ReactNode {
  const tag = t.tag;
  if (t.hidden) return createElement(Fragment, { key }, ...children);
  if (!ALLOWED_TAGS.has(tag)) return createElement("span", { key }, ...children);
  if (tag === "a") {
    const link = safeHref(String(t.attrGet("href") ?? ""), ctx);
    if (!link) return createElement("span", { key, className: "unsafe-link" }, ...children);
    return createElement(
      "a",
      link.external ? { key, href: link.href, rel: "noopener noreferrer nofollow", target: "_blank" } : { key, href: link.href },
      ...children,
    );
  }
  if (tag === "ol") {
    const start = Number(t.attrGet("start"));
    return createElement("ol", Number.isInteger(start) && start !== 1 ? { key, start } : { key }, ...children);
  }
  if (tag === "th" || tag === "td") {
    const className = alignClass(t);
    return createElement(tag, className ? { key, className } : { key }, ...children);
  }
  return createElement(tag, { key }, ...children);
}

function inline(tokens: Token[], ctx: LinkContext): ReactNode[] {
  const root: Frame = { tag: "", token: null, children: [] };
  const stack: Frame[] = [root];
  let key = 0;
  const top = () => stack[stack.length - 1]!;
  for (const t of tokens) {
    if (t.nesting === 1) {
      stack.push({ tag: t.tag, token: t, children: [] });
      continue;
    }
    if (t.nesting === -1) {
      const f = stack.length > 1 ? stack.pop()! : undefined;
      if (f?.token) top().children.push(elementFor(f.token, f.children, key++, ctx));
      continue;
    }
    switch (t.type) {
      case "text":
      case "html_inline":
        top().children.push(t.content);
        break;
      case "code_inline":
        top().children.push(createElement("code", { key: key++ }, t.content));
        break;
      case "softbreak":
        top().children.push("\n");
        break;
      case "hardbreak":
        top().children.push(createElement("br", { key: key++ }));
        break;
      case "image": {
        const alt = t.children?.map((c) => c.content).join("") || t.content || "image";
        const link = safeHref(String(t.attrGet("src") ?? ""), ctx);
        top().children.push(
          link?.external
            ? createElement("a", { key: key++, href: link.href, rel: "noopener noreferrer nofollow", target: "_blank", className: "image-link" }, `[image: ${alt}]`)
            : createElement("span", { key: key++, className: "image-link" }, `[image: ${alt}]`),
        );
        break;
      }
      default:
        if (t.content) top().children.push(t.content);
    }
  }
  // Unclosed frames (should not happen): keep their text.
  while (stack.length > 1) {
    const f = stack.pop()!;
    top().children.push(...f.children);
  }
  return root.children;
}

/** Render Markdown `source` as React elements. */
export function renderMarkdown(source: string, ctx: LinkContext): ReactNode {
  const tokens = md.parse(source, {});
  const root: Frame = { tag: "", token: null, children: [] };
  const stack: Frame[] = [root];
  let key = 0;
  const top = () => stack[stack.length - 1]!;
  for (const t of tokens) {
    if (t.nesting === 1) {
      stack.push({ tag: t.tag, token: t, children: [] });
      continue;
    }
    if (t.nesting === -1) {
      const f = stack.length > 1 ? stack.pop()! : undefined;
      if (f?.token) top().children.push(elementFor(f.token, f.children, key++, ctx));
      continue;
    }
    switch (t.type) {
      case "inline":
        top().children.push(createElement(Fragment, { key: key++ }, ...inline(t.children ?? [], ctx)));
        break;
      case "fence":
      case "code_block": {
        const lang = /^[A-Za-z0-9_+-]{1,32}$/.exec(t.info.trim().split(/\s+/)[0] ?? "")?.[0];
        top().children.push(
          createElement("pre", { key: key++ }, createElement("code", lang ? { className: `language-${lang}` } : {}, t.content)),
        );
        break;
      }
      case "hr":
        top().children.push(createElement("hr", { key: key++ }));
        break;
      case "html_block":
        top().children.push(createElement("p", { key: key++ }, t.content));
        break;
      default:
        if (t.content) top().children.push(t.content);
    }
  }
  while (stack.length > 1) {
    const f = stack.pop()!;
    top().children.push(...f.children);
  }
  return createElement("div", { className: "markdown" }, ...root.children);
}

export function Markdown({ source, ctx }: { source: string; ctx: LinkContext }) {
  return renderMarkdown(source, ctx);
}
