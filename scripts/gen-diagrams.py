#!/usr/bin/env python3
# SPDX-FileCopyrightText: 2026 Machine Ink and akb contributors
# SPDX-License-Identifier: Apache-2.0
"""Generate the README diagrams in docs/diagrams/*.svg.

    python3 scripts/gen-diagrams.py            # write the SVGs
    python3 scripts/gen-diagrams.py --check    # exit 1 if the crate edges drifted from Cargo

The crate diagram's edges are the transitive reduction of the workspace's internal
(non-dev) dependencies. `--check` compares them with `cargo metadata`, so CI or a
reviewer can tell when the picture is out of date. Output is deterministic.
Colours follow the viewer's light/dark preference (prefers-color-scheme).
"""

from __future__ import annotations

import json
import subprocess
import sys
from pathlib import Path
from xml.sax.saxutils import escape

ROOT = Path(__file__).resolve().parent.parent
OUT = ROOT / "docs" / "diagrams"

FONT = "-apple-system, BlinkMacSystemFont, 'Segoe UI', Helvetica, Arial, sans-serif"
MONO = "ui-monospace, SFMono-Regular, Menlo, Consolas, monospace"

STYLE = f"""
  <style>
    .bg {{ fill: #ffffff; }}
    .title {{ font: 600 18px {FONT}; fill: #1f2328; }}
    .sub {{ font: 13px {FONT}; fill: #59636e; }}
    .name {{ font: 600 14px {MONO}; fill: #1f2328; }}
    .desc {{ font: 12px {FONT}; fill: #59636e; }}
    .ext {{ font: 11px {MONO}; fill: #59636e; }}
    .label {{ font: 12px {FONT}; fill: #1f2328; }}
    .small {{ font: 11px {FONT}; fill: #59636e; }}
    .group {{ font: 600 12px {FONT}; fill: #59636e; letter-spacing: .04em; }}
    .wasm {{ fill: #ddf4ff; stroke: #0969da; }}
    .native {{ fill: #f6f8fa; stroke: #8c959f; }}
    .bin {{ fill: #fff8c5; stroke: #9a6700; }}
    .store {{ fill: #dafbe1; stroke: #1a7f37; }}
    .edge {{ fill: #fbefff; stroke: #8250df; }}
    .frame {{ fill: none; stroke: #d1d9e0; stroke-dasharray: 5 4; }}
    .box {{ stroke-width: 1.5; }}
    .line {{ stroke: #59636e; stroke-width: 1.5; fill: none; }}
    .line.strong {{ stroke: #1f2328; }}
    .line.dash {{ stroke-dasharray: 5 4; }}
    .arrow {{ fill: #59636e; }}
    @media (prefers-color-scheme: dark) {{
      .bg {{ fill: #0d1117; }}
      .title, .name, .label {{ fill: #f0f6fc; }}
      .sub, .desc, .ext, .small, .group {{ fill: #9198a1; }}
      .wasm {{ fill: #0c2d6b; stroke: #4493f8; }}
      .native {{ fill: #151b23; stroke: #656c76; }}
      .bin {{ fill: #3d2e00; stroke: #d29922; }}
      .store {{ fill: #0f2d1a; stroke: #3fb950; }}
      .edge {{ fill: #2a1745; stroke: #a371f7; }}
      .frame {{ stroke: #3d444d; }}
      .line {{ stroke: #9198a1; }}
      .line.strong {{ stroke: #f0f6fc; }}
      .arrow {{ fill: #9198a1; }}
    }}
  </style>"""

DEFS = """
  <defs>
    <marker id="arrow" viewBox="0 0 10 10" refX="9" refY="5" markerWidth="7" markerHeight="7" orient="auto-start-reverse">
      <path class="arrow" d="M0,0 L10,5 L0,10 z"/>
    </marker>
  </defs>"""


class Svg:
    def __init__(self, width: int, height: int, title: str, desc: str):
        self.w, self.h = width, height
        self.parts: list[str] = []
        self.title, self.desc = title, desc

    def add(self, s: str) -> None:
        self.parts.append(s)

    def text(self, x, y, s, cls, anchor="middle"):
        self.add(f'  <text x="{x}" y="{y}" class="{cls}" text-anchor="{anchor}">{escape(s)}</text>')

    def box(self, x, y, w, h, cls, lines: list[tuple[str, str]], rx=8):
        self.add(f'  <rect x="{x}" y="{y}" width="{w}" height="{h}" rx="{rx}" class="box {cls}"/>')
        n = len(lines)
        total = sum(18 if c == "name" else 15 for _, c in lines)
        cy = y + (h - total) / 2 + 12
        for s, c in lines:
            self.text(x + w / 2, round(cy, 1), s, c)
            cy += 18 if c == "name" else 15
        _ = n

    def path(self, d, cls="line", arrow=True):
        m = ' marker-end="url(#arrow)"' if arrow else ""
        self.add(f'  <path d="{d}" class="{cls}"{m}/>')

    def render(self) -> str:
        head = (
            f'<svg xmlns="http://www.w3.org/2000/svg" width="{self.w}" height="{self.h}" '
            f'viewBox="0 0 {self.w} {self.h}" role="img" aria-labelledby="t d">\n'
            f"  <title id=\"t\">{escape(self.title)}</title>\n"
            f"  <desc id=\"d\">{escape(self.desc)}</desc>"
        )
        body = "\n".join(self.parts)
        return f'{head}{STYLE}{DEFS}\n  <rect class="bg" width="100%" height="100%"/>\n{body}\n</svg>\n'


# --------------------------------------------------------------------------------------------
# 1. Crate graph
# --------------------------------------------------------------------------------------------

# name: (x, y, kind, description, external highlights)
BW, BH = 196, 70
CRATES = {
    "akb": (60, 92, "bin", "CLI binary", "clap · tokio"),
    "akb-server": (402, 92, "bin", "OCI registry binary", "axum · object_store · otel"),
    "akb-wasm": (744, 92, "wasm", "WebAssembly bindings", "wasm-bindgen"),
    "akb-mcp": (60, 222, "native", "MCP server tools", "rmcp"),
    "akb-oci": (402, 222, "native", "OCI artifacts, client, referrers", "reqwest · tar · flate2"),
    "akb-ontology": (276, 352, "native", "registry, mapping, coverage", "oxttl"),
    "akb-rdf": (276, 482, "native", "RDF, JSON-LD, SPARQL, SHACL", "oxigraph · grafeo"),
    "akb-memory": (40, 612, "native", "agent memory store", ""),
    "akb-aixf": (306, 612, "wasm", "AI-XF: ids, links, federation", "sha2"),
    "akb-linkml": (572, 612, "wasm", "schemas, validation, generators", ""),
    "akb-okf": (306, 742, "wasm", "OKF v0.3 core", "saphyr · pulldown-cmark"),
}

# Transitive reduction of the internal dependency graph (checked by --check).
EDGES = [
    ("akb", "akb-mcp"),
    ("akb", "akb-oci"),
    ("akb-server", "akb-oci"),
    ("akb-wasm", "akb-aixf"),
    ("akb-wasm", "akb-linkml"),
    ("akb-mcp", "akb-memory"),
    ("akb-mcp", "akb-ontology"),
    ("akb-oci", "akb-aixf"),
    ("akb-oci", "akb-ontology"),
    ("akb-ontology", "akb-rdf"),
    ("akb-rdf", "akb-linkml"),
    ("akb-aixf", "akb-okf"),
    ("akb-linkml", "akb-okf"),
    ("akb-memory", "akb-aixf"),
]


def cargo_edges() -> set[tuple[str, str]]:
    meta = json.loads(subprocess.run(["cargo", "metadata", "--format-version", "1", "--no-deps"], cwd=ROOT, capture_output=True, text=True, check=True).stdout)
    names = {p["name"] for p in meta["packages"]}
    g = {p["name"]: {d["name"] for d in p["dependencies"] if d["name"] in names and d["kind"] is None} for p in meta["packages"]}

    def reach(n, seen=None):
        seen = set() if seen is None else seen
        for d in g[n]:
            if d not in seen:
                seen.add(d)
                reach(d, seen)
        return seen

    return {(n, d) for n in g for d in g[n] if not any(d in reach(o) for o in g[n] if o != d)}


def anchor(name, side):
    x, y, *_ = CRATES[name]
    return {"top": (x + BW / 2, y), "bottom": (x + BW / 2, y + BH), "left": (x, y + BH / 2), "right": (x + BW, y + BH / 2)}[side]


def crate_diagram() -> str:
    s = Svg(1000, 880, "akb crate dependency graph", "Workspace crates and their direct internal dependencies (transitive reduction). Blue crates are WASM-safe, yellow are binaries, grey are native libraries.")
    s.text(40, 40, "akb workspace: crates and dependencies", "title", "start")
    s.text(40, 62, "An arrow means “uses directly” (transitive edges omitted). Main external crates in grey monospace.", "sub", "start")

    def edge(a, b, d=None):
        if d is None:
            (x1, y1), (x2, y2) = anchor(a, "bottom"), anchor(b, "top")
            my = (y1 + y2) / 2
            d = f"M{x1},{y1} C{x1},{my} {x2},{my} {x2},{y2 - 2}"
        s.path(d, "line")

    # Routed edges (hand-tuned to avoid crossing boxes).
    (ax, ay) = anchor("akb", "right")
    (ox, oy) = anchor("akb-oci", "left")
    edge("akb", "akb-oci", f"M{ax},{ay} C{ax + 70},{ay} {ox - 70},{oy} {ox - 2},{oy}")
    edge("akb", "akb-mcp")
    edge("akb-server", "akb-oci")
    wx, wy = anchor("akb-wasm", "bottom")
    lx, ly = anchor("akb-linkml", "top")
    edge("akb-wasm", "akb-linkml", f"M{wx + 30},{wy} C{wx + 30},{wy + 260} {lx + 40},{ly - 160} {lx + 40},{ly - 2}")
    ix, iy = anchor("akb-aixf", "right")
    edge("akb-wasm", "akb-aixf", f"M{wx - 30},{wy} C{wx - 30},{wy + 330} {ix + 60},{iy - 8} {ix + 2},{iy - 8}")
    mx, my = anchor("akb-mcp", "bottom")
    edge("akb-mcp", "akb-memory", f"M{mx - 40},{my} C{mx - 40},{my + 160} {mx - 20},{my + 160} {mx - 20},{612 - 2}")
    edge("akb-mcp", "akb-ontology", f"M{mx + 20},{my} C{mx + 20},{my + 40} {374 - 40},{352 - 40} {374 - 40},{352 - 2}")
    tx, ty = anchor("akb-aixf", "top")
    edge("akb-oci", "akb-aixf", f"M{500 + 30},{292} C{500 + 30},{460} {tx + 60},{ty - 120} {tx + 60},{ty - 2}")
    edge("akb-oci", "akb-ontology", f"M{500 - 30},{292} C{500 - 30},{322} {374 + 40},{322} {374 + 40},{352 - 2}")
    edge("akb-ontology", "akb-rdf")
    rx_, ry_ = anchor("akb-rdf", "right")
    gx, gy = anchor("akb-linkml", "left")
    edge("akb-rdf", "akb-linkml", f"M{rx_},{ry_} C{rx_ + 70},{ry_} {gx - 70},{gy} {gx - 2},{gy}")
    edge("akb-aixf", "akb-okf")
    edge("akb-linkml", "akb-okf")
    (ex, ey) = anchor("akb-memory", "right")
    (jx, jy) = anchor("akb-aixf", "left")
    edge("akb-memory", "akb-aixf", f"M{ex},{ey} C{ex + 30},{ey} {jx - 30},{jy} {jx - 2},{jy}")

    for name, (x, y, kind, desc, ext) in CRATES.items():
        lines = [(name, "name"), (desc, "desc")]
        if ext:
            lines.append((ext, "ext"))
        s.box(x, y, BW, BH, kind, lines)

    # Legend
    lx, ly = 600, 760
    for i, (cls, label) in enumerate([("bin", "binary"), ("wasm", "WASM-safe library (no fs / clock without the fs feature)"), ("native", "native library")]):
        yy = ly + i * 26
        s.add(f'  <rect x="{lx}" y="{yy}" width="22" height="16" rx="4" class="box {cls}"/>')
        s.text(lx + 32, yy + 12.5, label, "label", "start")
    return s.render()


# --------------------------------------------------------------------------------------------
# 2. Data flow
# --------------------------------------------------------------------------------------------


def data_diagram() -> str:
    s = Svg(1040, 620, "akb data flow", "How a bundle flows through akb-okf, akb-aixf, akb-linkml, akb-ontology and akb-rdf into validation findings, RDF, JSON-LD, SPARQL and SHACL, consumed by the CLI, MCP server, registry and WASM bindings.")
    s.text(40, 40, "From markdown bundle to knowledge graph", "title", "start")
    s.text(40, 62, "One parse, one projection; every output reads the same model.", "sub", "start")

    W, H = 200, 64
    s.box(40, 110, W, 84, "store", [("bundle/", "name"), ("*.md: YAML frontmatter", "desc"), ("+ markdown body, assets", "desc"), ("index.md · log.md · manifest", "small")])
    s.box(40, 360, W, H, "store", [("*.linkml.yaml", "name"), ("OKF + AI-XF schemas", "desc")])
    s.box(40, 460, W, H, "store", [(".okf/ontology.yaml", "name"), ("type → class mappings", "desc")])

    s.box(300, 110, W, H, "wasm", [("akb-okf", "name"), ("parse · discover · validate", "desc")])
    s.box(300, 220, W, H, "wasm", [("akb-aixf", "name"), ("ids · typed links · canonical", "desc")])
    s.box(300, 360, W, H, "wasm", [("akb-linkml", "name"), ("validate · generate", "desc")])
    s.box(300, 460, W, H, "native", [("akb-ontology", "name"), ("rdf:type from mappings", "desc")])

    s.box(570, 270, 210, 84, "native", [("akb-rdf", "name"), ("one projection", "desc"), ("okf · aixf · aixfrel · okfx", "ext")])

    OX, OW = 830, 180
    outs = [
        (110, "findings", "rule IDs · JSON · SARIF"),
        (176, "graph · search · index", "BM25 · backlinks · index.md"),
        (242, "Turtle · JSON-LD", "N-Triples · same triples"),
        (308, "SPARQL 1.1", "Oxigraph · Grafeo"),
        (374, "SHACL Core", "Grafeo → concept IDs"),
        (460, "schema artifacts", "JSON Schema · SHACL · OWL"),
        (526, "JSON-LD @context", "generated from LinkML"),
    ]
    for y, a1, b1 in outs:
        s.box(OX, y, OW, 54, "native", [(a1, "label"), (b1, "small")], rx=6)

    p = s.path
    p("M240,152 L298,142")  # bundle -> okf
    p("M400,174 L400,218")  # okf -> aixf
    p("M240,392 L298,392")  # schemas -> linkml
    p("M240,492 L298,492")  # ontology.yaml -> akb-ontology
    p("M500,150 C545,150 545,290 568,290", "line dash")  # okf -> rdf (concepts)
    p("M500,252 C540,252 540,305 568,305")  # aixf -> rdf (typed links)
    p("M500,392 C540,392 540,330 568,330")  # linkml -> rdf (frontmatter triples)
    p("M500,492 C550,492 600,420 640,356")  # ontology -> rdf
    p("M500,128 C650,128 700,137 828,137")  # okf -> findings
    p("M500,142 C650,142 700,203 828,203")  # okf -> graph/search
    for y in (269, 335, 401):
        p(f"M780,312 C805,312 805,{y} 828,{y}")
    p("M500,404 C640,404 700,487 828,487")  # linkml -> schema artifacts
    p("M500,414 C620,414 660,553 828,553")  # linkml -> context

    s.add('  <rect x="40" y="590" width="970" height="0" class="frame"/>')
    s.text(525, 606, "consumed by:  akb (CLI)  ·  akb mcp (agents)  ·  akb-server (/akb/v1, reports)  ·  akb-wasm (browser, Node)", "label")
    return s.render()


# --------------------------------------------------------------------------------------------
# 3. Distribution
# --------------------------------------------------------------------------------------------


def distribution_diagram() -> str:
    s = Svg(1000, 660, "akb distribution and federation", "akb push sends bundles as sha512-addressed OCI artifacts to akb-server, which stores them on the filesystem, in memory, or in S3/R2 and serves an AI-XF federation; consumers pull the federation by digest and resolve offline. On Cloudflare a Worker routes to a Container backed by R2.")
    s.text(40, 40, "Distribution: OCI registry, referrers and federation", "title", "start")
    s.text(40, 62, "Bundles are OCI artifacts addressed by sha512; federations pin them by digest.", "sub", "start")

    # producers
    s.box(40, 110, 190, 70, "bin", [("akb push", "name"), ("--attach-report", "small"), ("sha512 layer/config/manifest", "small")])
    s.box(40, 205, 190, 60, "native", [("oras / any OCI client", "label"), ("sha256 or sha512", "small")])
    s.box(40, 290, 190, 82, "edge", [("referrers", "label"), ("validation report", "small"), ("signatures · SBOMs", "small"), ("subject → bundle manifest", "small")])

    # server
    s.add('  <rect x="300" y="96" width="400" height="304" rx="10" class="frame"/>')
    s.text(316, 116, "AKB-SERVER", "group", "start")
    s.box(320, 130, 360, 60, "bin", [("/v2/  OCI Distribution v1.1", "name"), ("blobs · uploads · manifests · tags · referrers", "small")])
    s.box(320, 206, 360, 72, "bin", [("/akb/v1/  AI-XF federation", "name"), ("federation · resolve (§9.2) · concepts · search", "small"), ("schemas · JSON-LD · token", "small")])
    s.box(320, 300, 155, 82, "native", [("push policy", "label"), ("namespace match", "small"), ("sha512 for bundles", "small"), ("level · scoped tokens", "small")])
    s.box(525, 300, 155, 82, "native", [("operations", "label"), ("GC · upload TTL", "small"), ("tracing · OTLP", "small"), ("/metrics · probes", "small")])

    # storage
    s.text(776, 116, "STORAGE", "group", "start")
    for i, (a1, b1) in enumerate([("--storage <dir>", "filesystem"), ("--memory", "tests"), ("s3://bucket", "S3-compatible"), ("r2://bucket", "Cloudflare R2")]):
        s.box(760, 130 + i * 62, 200, 50, "store", [(a1, "name"), (b1, "small")])

    # consumers
    s.add('  <rect x="40" y="450" width="660" height="110" rx="10" class="frame"/>')
    s.text(56, 470, "CONSUMER", "group", "start")
    s.box(56, 482, 190, 62, "store", [("federation.ai-xf.yaml", "name"), ("source: oci · ref · sha512", "small")])
    s.box(266, 482, 200, 62, "bin", [("akb federation pull", "name"), ("verify digests (--require-report)", "small")])
    s.box(486, 482, 200, 62, "bin", [("akb aixf resolve", "name"), (".akb/oci/sha512/<hex> · offline", "small")])

    # Cloudflare
    s.add('  <rect x="720" y="450" width="240" height="190" rx="10" class="frame"/>')
    s.text(736, 470, "CLOUDFLARE", "group", "start")
    s.box(736, 482, 208, 40, "edge", [("Worker (routing)", "label")], rx=6)
    s.box(736, 538, 208, 40, "edge", [("Durable Object → Container", "label")], rx=6)
    s.box(736, 594, 208, 36, "store", [("R2 bucket", "label")], rx=6)
    s.path("M840,522 L840,536")
    s.path("M840,578 L840,592")

    p = s.path
    p("M230,145 L318,158", "line strong")  # akb push -> /v2
    p("M230,235 C270,235 280,172 318,168")  # oras -> /v2
    p("M230,331 C285,331 285,190 318,180", "line dash")  # referrers attach -> /v2
    p("M680,155 L758,155")
    p("M680,165 C720,165 720,217 758,217")
    p("M680,175 C720,175 720,279 758,279")
    p("M680,185 C720,185 720,341 758,341")
    # From /akb/v1 down through the gap between the two lower boxes.
    p("M490,278 L490,404 C490,440 151,440 151,480")  # federation manifest
    p("M510,278 L510,404 C510,440 366,440 366,480", "line dash")  # blobs pulled from /v2
    s.text(474, 420, "GET /akb/v1/federation", "small", "end")
    s.text(518, 420, "GET /v2/… blobs (sha512)", "small", "start")
    p("M246,513 L264,513")
    p("M466,513 L484,513")
    p("M960,341 C995,360 995,612 946,612", "line dash")  # r2:// is the Cloudflare R2 bucket
    s.text(972, 460, "same", "small", "end")
    s.text(972, 474, "bucket", "small", "end")
    return s.render()


def main() -> int:
    if "--check" in sys.argv:
        want = cargo_edges()
        have = set(EDGES)
        if want != have:
            print("crate diagram is out of date with Cargo.toml dependencies:")
            for e in sorted(want - have):
                print("  missing", " -> ".join(e))
            for e in sorted(have - want):
                print("  extra  ", " -> ".join(e))
            return 1
        print("crate diagram edges match cargo metadata")
        return 0
    OUT.mkdir(parents=True, exist_ok=True)
    for name, svg in [("crates.svg", crate_diagram()), ("data-flow.svg", data_diagram()), ("distribution.svg", distribution_diagram())]:
        (OUT / name).write_text(svg)
        print(f"wrote {OUT.relative_to(ROOT) / name}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
