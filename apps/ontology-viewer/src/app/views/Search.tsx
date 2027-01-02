// SPDX-FileCopyrightText: 2026 Machine Ink and akb contributors
// SPDX-License-Identifier: Apache-2.0
import { useEffect, useState } from "react";
import { api } from "../api.ts";
import { Await, Badge, TrustBadge, useAsync } from "../components.tsx";
import { href } from "../router.ts";
import type { SearchResponse } from "../types.ts";

export interface SearchFormProps {
  q: string;
  ns?: string;
  namespaces: string[];
  navigate?: (hash: string) => void;
}

export function SearchForm({ q, ns, namespaces, navigate = (h) => (location.hash = h) }: SearchFormProps) {
  const [text, setText] = useState(q);
  const [namespace, setNamespace] = useState(ns ?? "");
  useEffect(() => setText(q), [q]);
  useEffect(() => setNamespace(ns ?? ""), [ns]);
  return (
    <form
      role="search"
      className="search-form"
      onSubmit={(e) => {
        e.preventDefault();
        if (text.trim()) navigate(href.search(text.trim(), namespace || undefined));
      }}
    >
      <label>
        Query <input type="search" name="q" value={text} onChange={(e) => setText(e.currentTarget.value)} required />
      </label>{" "}
      <label>
        Namespace{" "}
        <select name="ns" value={namespace} onChange={(e) => setNamespace(e.currentTarget.value)}>
          <option value="">all bundles</option>
          {namespaces.map((n) => (
            <option key={n} value={n}>
              {n}
            </option>
          ))}
        </select>
      </label>{" "}
      <button type="submit">Search</button>
    </form>
  );
}

export function SearchResults({ data }: { data: SearchResponse }) {
  if (data.results.length === 0) return <p role="status">No concepts match “{data.query}”.</p>;
  return (
    <>
      <p role="status">
        {data.count} {data.count === 1 ? "result" : "results"} for “{data.query}”{data.namespace ? ` in ${data.namespace}` : ""}.
      </p>
      <ol className="results">
        {data.results.map((r) => (
          <li key={r.ref}>
            <h2>
              <a href={href.concept(r.namespace, r.id)}>{r.title}</a>
            </h2>
            <p className="muted">
              <code>{r.ref}</code> · <Badge kind="type">{r.type}</Badge> <Badge kind={`status-${r.status}`}>{r.status}</Badge>{" "}
              <TrustBadge tier={r.trust_tier} /> · score {r.score.toFixed(2)}
            </p>
            {r.description ? <p>{r.description}</p> : null}
          </li>
        ))}
      </ol>
    </>
  );
}

export function SearchView({ q, ns }: { q: string; ns?: string }) {
  const bundles = useAsync(() => api.bundles(), []);
  const namespaces = bundles.state === "ok" ? bundles.data.bundles.map((b) => b.namespace).sort() : ns ? [ns] : [];
  const results = useAsync(
    () => (q.trim() ? api.search(q.trim(), { namespace: ns }) : Promise.resolve(null)),
    [q, ns],
  );
  return (
    <section>
      <h1 tabIndex={-1}>Search</h1>
      <SearchForm q={q} ns={ns} namespaces={namespaces} />
      {q.trim() ? <Await value={results} what="results">{(d) => (d ? <SearchResults data={d} /> : null)}</Await> : null}
    </section>
  );
}
