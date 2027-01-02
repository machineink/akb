// SPDX-FileCopyrightText: 2026 Machine Ink and akb contributors
// SPDX-License-Identifier: Apache-2.0
import { describe, expect, test } from "bun:test";
import { renderToStaticMarkup } from "react-dom/server";
import { type LinkContext, renderMarkdown, safeHref } from "../src/app/markdown.tsx";

const ctx: LinkContext = {
  ns: "akb",
  path: "components/akb-wasm.md",
  idForPath: (p) => ({ "components/akb-okf": "akb-okf", "specs/okf-v0-3": "okf-v0-3" })[p],
};
const html = (src: string) => renderToStaticMarkup(<>{renderMarkdown(src, ctx)}</>);

/** Every start tag in the output, with its attributes. */
const tags = (out: string) => [...out.matchAll(/<([a-z0-9]+)((?:\s[^>]*)?)>/gi)].map((m) => ({ name: m[1]!.toLowerCase(), attrs: m[2]! }));

const ALLOWED = new Set(["div", "p", "h1", "h2", "h3", "h4", "h5", "h6", "ul", "ol", "li", "blockquote", "table", "thead", "tbody", "tr", "th", "td", "strong", "em", "s", "code", "pre", "hr", "br", "a", "span"]);

function expectSafe(out: string) {
  for (const t of tags(out)) {
    expect(ALLOWED.has(t.name)).toBe(true);
    expect(t.attrs).not.toMatch(/\son[a-z]+\s*=/i);
    expect(t.attrs).not.toMatch(/\s(style|src|srcset|formaction|action)\s*=/i);
    const href = /href="([^"]*)"/.exec(t.attrs)?.[1];
    if (href !== undefined) expect(href).toMatch(/^(https?:|mailto:|#\/)/);
  }
}

describe("markdown sanitising", () => {
  test("script tags are text", () => {
    const out = html("<script>alert(1)</script>\n\ninline <script>alert(2)</script>");
    expect(out).not.toContain("<script");
    expect(out).toContain("&lt;script&gt;alert(1)&lt;/script&gt;");
    expectSafe(out);
  });

  test("raw HTML is never rendered", () => {
    const out = html('<div><iframe src="https://evil"></iframe></div>\n\n<img src=x onerror=alert(1)> <svg onload=alert(1)>\n\n<a href="javascript:alert(1)">x</a>');
    expect(out).not.toMatch(/<(iframe|img|svg|div><iframe)/i);
    expect(out).toContain("&lt;iframe");
    expectSafe(out);
  });

  test("event handlers never become attributes", () => {
    const out = html('<b onclick="steal()">bold</b> [x](https://ok.example "t" onclick=evil) <p onmouseover=x>');
    expectSafe(out);
  });

  test("javascript:, data:, vbscript: and obfuscated schemes are not links", () => {
    for (const link of [
      "javascript:alert(1)",
      "JaVaScRiPt:alert(1)",
      "javascript&#58;alert(1)",
      "java%0ascript:alert(1)",
      "&#x6A;avascript:alert(1)",
      "data:text/html,<script>alert(1)</script>",
      "vbscript:msgbox(1)",
      "file:///etc/passwd",
      "//evil.example/x",
    ]) {
      const out = html(`[click](${link}) <${link}>`);
      expect(out).not.toMatch(/href="(?!https?:|mailto:|#\/)/);
      expect(out.toLowerCase()).not.toContain('href="javascript');
      expectSafe(out);
    }
    expect(safeHref("java\tscript:alert(1)", ctx)).toBeUndefined();
    expect(safeHref(" javascript:alert(1)", ctx)).toBeUndefined();
  });

  test("images do not load: they become labelled links", () => {
    const out = html("![logo](https://evil.example/pixel.png) ![local](img.png)");
    expect(out).not.toContain("<img");
    expect(out).toContain("[image: logo]");
    expectSafe(out);
  });

  test("attribute values are escaped", () => {
    const out = html('[x](https://ok.example/?a="><script>alert(1)</script>)');
    expect(out).not.toContain("<script");
    expectSafe(out);
  });
});

describe("markdown links", () => {
  test("http(s) and mailto links are external and open without a referrer", () => {
    const out = html("[site](https://example.com/a) and [mail](mailto:a@example.com)");
    expect(out).toContain('<a href="https://example.com/a" rel="noopener noreferrer nofollow" target="_blank">site</a>');
    expect(out).toContain('href="mailto:a@example.com"');
  });

  test("ai-xf references and in-app routes link inside the app", () => {
    const out = html("[other](ai-xf://ext/thing) [route](#/b/akb)");
    expect(out).toContain('<a href="#/c/ext/thing">other</a>');
    expect(out).toContain('<a href="#/b/akb">route</a>');
  });

  test("relative .md links resolve to concepts of the same bundle", () => {
    const out = html("[okf](akb-okf.md) [spec](../specs/okf-v0-3.md#intro) [unknown](other/x.md) [out](../../../x.md)");
    expect(out).toContain('<a href="#/c/akb/akb-okf">okf</a>');
    expect(out).toContain('<a href="#/c/akb/okf-v0-3">spec</a>');
    expect(out).toContain('<a href="#/c/akb/components/other/x">unknown</a>');
    expect(out).toContain('<span class="unsafe-link">out</span>');
  });

  test("fragment-only and non-Markdown relative links are text", () => {
    const out = html("[top](#intro) [file](notes.txt)");
    expect(out).not.toContain("<a ");
  });
});

describe("markdown structure", () => {
  test("headings, lists, tables, code and quotes render", () => {
    const out = html("# Title\n\n3. three\n4. four\n\n| a | b |\n|:-|-:|\n| 1 | 2 |\n\n```js onclick=x\nlet x = '<b>';\n```\n\n> quote\n\n`code` **bold** *em* ~~del~~\n\n---");
    expect(out).toContain("<h1>Title</h1>");
    expect(out).toContain('<ol start="3"><li>three</li><li>four</li></ol>');
    expect(out).toContain('<th class="align-left">a</th><th class="align-right">b</th>');
    expect(out).toContain('<pre><code class="language-js">let x = &#x27;&lt;b&gt;&#x27;;\n</code></pre>');
    expect(out).toContain("<blockquote><p>quote</p></blockquote>");
    expect(out).toContain("<code>code</code> <strong>bold</strong> <em>em</em> <s>del</s>");
    expect(out).toContain("<hr/>");
    expectSafe(out);
  });
});
