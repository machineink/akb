// SPDX-FileCopyrightText: 2026 Machine Ink and akb contributors
// SPDX-License-Identifier: Apache-2.0
import { useEffect, useRef, useSyncExternalStore } from "react";
import { type Route, href, parseHash } from "./router.ts";
import { BundleView } from "./views/Bundle.tsx";
import { ConceptView } from "./views/Concept.tsx";
import { FederationView } from "./views/Federation.tsx";
import { GraphView } from "./views/Graph.tsx";
import { OntologyView } from "./views/Ontology.tsx";
import { ReportView } from "./views/Report.tsx";
import { SearchView } from "./views/Search.tsx";
import { VersionsView } from "./views/Versions.tsx";

function subscribe(onChange: () => void): () => void {
  window.addEventListener("hashchange", onChange);
  return () => window.removeEventListener("hashchange", onChange);
}

export function RouteView({ route }: { route: Route }) {
  switch (route.view) {
    case "federation":
      return <FederationView />;
    case "bundle":
      return <BundleView ns={route.ns} />;
    case "versions":
      return <VersionsView ns={route.ns} />;
    case "report":
      return <ReportView ns={route.ns} digest={route.digest} />;
    case "graph":
      return <GraphView key={route.ns} ns={route.ns} focus={route.focus} depth={route.depth} />;
    case "ontology":
      return <OntologyView ns={route.ns} />;
    case "concept":
      return <ConceptView ns={route.ns} id={route.id} />;
    case "search":
      return <SearchView q={route.q} ns={route.ns} />;
    case "not-found":
      return (
        <section>
          <h1 tabIndex={-1}>Not found</h1>
          <p>
            Nothing lives at <code>{route.hash}</code>. <a href={href.federation()}>Back to the federation</a>.
          </p>
        </section>
      );
  }
}

export function Shell({ route }: { route: Route }) {
  return (
    <>
      <a className="skip-link" href="#main" onClick={(e) => {
        e.preventDefault();
        document.getElementById("main")?.focus();
      }}>
        Skip to content
      </a>
      <header className="site">
        <a className="brand" href={href.federation()}>
          akb ontology viewer
        </a>
        <nav aria-label="Main">
          <ul>
            <li>
              <a href={href.federation()} aria-current={route.view === "federation" ? "page" : undefined}>
                Federation
              </a>
            </li>
            <li>
              <a href={href.search("")} aria-current={route.view === "search" ? "page" : undefined}>
                Search
              </a>
            </li>
          </ul>
        </nav>
      </header>
      <main id="main" tabIndex={-1}>
        <RouteView route={route} />
      </main>
    </>
  );
}

export function App() {
  const hash = useSyncExternalStore(subscribe, () => location.hash, () => "");
  const route = parseHash(hash);
  const first = useRef(true);
  // Move focus to the new page's heading so screen readers announce the navigation.
  useEffect(() => {
    if (first.current) {
      first.current = false;
      return;
    }
    const t = setTimeout(() => (document.querySelector<HTMLElement>("main h1") ?? document.getElementById("main"))?.focus(), 0);
    window.scrollTo(0, 0);
    return () => clearTimeout(t);
  }, [hash]);
  return <Shell route={route} />;
}
