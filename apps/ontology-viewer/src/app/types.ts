// SPDX-FileCopyrightText: 2026 Machine Ink and akb contributors
// SPDX-License-Identifier: Apache-2.0
/** Response shapes of akb-server's `/akb/v1` API (see README: Design). */

export type TrustTier = "unverified" | "machine-confirmed" | "human-reviewed" | (string & {});

export interface ReportSummary {
  digest: string;
  producer?: string | null;
  created?: string | null;
  errors?: number | null;
  warnings?: number | null;
  aixf_level?: string | number | null;
}

export interface Referrer {
  digest: string;
  artifactType?: string | null;
  annotations?: Record<string, string> | null;
}

export interface BundleSummary {
  namespace: string;
  name?: string | null;
  description?: string | null;
  repository: string;
  tag?: string | null;
  tags?: string[];
  latest?: boolean | null;
  ref: string;
  digest: string;
  layer_digest: string;
  size?: number;
  pushed_at?: string;
  level?: number | null;
  counts?: { concepts: number };
  findings?: { errors: number; warnings: number };
  referrers?: Referrer[];
  report?: ReportSummary | null;
}

export interface BundlesResponse {
  federation?: string | null;
  order?: string[];
  bundles: BundleSummary[];
  count: number;
}

export interface ConceptItem {
  namespace: string;
  id: string;
  ref: string;
  concept_id: string;
  path: string;
  type: string;
  title: string;
  description?: string | null;
  status: string;
  trust_tier: TrustTier;
}

/** Counts by name. The server sends an object; arrays of pairs are accepted too. */
export type Counts = Record<string, number> | Array<[string, number]> | Array<{ name?: string; key?: string; count: number }>;

export interface Describe {
  by_type?: Counts;
  by_tag?: Counts;
  by_status?: Counts;
  by_trust?: Counts;
}

export interface Finding {
  concept_id: string;
  path: string;
  rule: string;
  severity: "ERROR" | "WARN" | "INFO" | (string & {});
  message: string;
  line?: number;
  suggestion?: string;
}

export interface BundleDetail extends BundleSummary {
  unmet?: Array<[number, string]> | Array<{ level: number; reason: string }>;
  validation?: { findings: Finding[]; errors: number; warnings: number; infos: number } | null;
  concepts: ConceptItem[];
  describe?: Describe;
}

export interface VersionEntry {
  tag: string;
  digest: string;
  /** The manifest's `org.opencontainers.image.created` annotation. */
  created?: string | null;
  pushed_at?: string | null;
  held: boolean;
  level?: number | null;
  report?: ReportSummary | null;
}

export interface VersionsResponse {
  namespace: string;
  repository: string;
  versions: VersionEntry[];
}

export interface ReportCounts {
  errors: number;
  warnings: number;
  infos: number;
}

export interface ReportSection extends ReportCounts {
  schema?: string;
  conforms?: boolean;
  findings: Finding[];
}

/** `application/vnd.akb.validation-report.v1+json`. */
export interface ValidationReport {
  schema: string;
  tool: { name: string; version: string };
  bundle: { digest: string; namespace?: string | null; name?: string | null };
  generated_at?: string | null;
  evaluated_at: string;
  okf_version?: string | null;
  spec_version?: string;
  aixf_level?: number | null;
  unmet: Array<{ level: number; reason: string }>;
  summary: ReportCounts & { valid: boolean };
  sections: { okf: ReportSection; aixf: ReportSection; linkml: ReportSection; shacl: ReportSection };
}

export interface Backlink {
  from: string;
  ref: string;
  rel: string;
  title?: string | null;
}

export interface TrustAssessment {
  tier: TrustTier;
  current?: number[];
  superseded?: number[];
  ignored?: number[];
  last_verified_at?: string;
}

export interface ConceptDetail extends ConceptItem {
  frontmatter: Record<string, unknown>;
  frontmatter_text?: string;
  trust: TrustAssessment;
  freshness: "fresh" | "stale" | "malformed" | (string & {});
  current: boolean;
  body: string;
  provenance: { repository: string; tag?: string | null; digest: string; layer_digest: string; ref: string };
  warnings?: string[];
  backlinks?: Backlink[];
  successors?: string[];
}

export interface GraphNode {
  id: string;
  ref: string;
  type: string;
  title: string;
  status: string;
  trust_tier: TrustTier;
}

export type EdgeOrigin = "declared" | "inverse" | "body";

export interface GraphEdge {
  from: string;
  /** `unresolved`: the reference as written, which names no concept. */
  to: { namespace?: string | null; id: string; unresolved?: boolean };
  rel: string;
  origin: EdgeOrigin;
  tier?: string | null;
  state?: string | null;
}

export interface BundleGraph {
  namespace: string;
  nodes: GraphNode[];
  edges: GraphEdge[];
}

export interface OntologyInfo {
  prefix: string;
  iri: string;
  title?: string | null;
  version?: string | null;
  classes: number;
  properties: number;
  /** The ontology file could not be read. */
  error?: string | null;
}

export interface OntologyMapping {
  type: string;
  class: string;
  curie: string;
  label?: string | null;
  /** Number of concepts of the type (a list of concept ids is accepted too). */
  concepts: number | string[];
}

export interface TypeCoverage {
  type: string;
  count: number;
  concept_ids?: string[];
  mapped_class?: string;
  class_iri?: string;
  status: "mapped" | "unmapped" | "unknown-class" | "deprecated-class" | (string & {});
}

export interface OverrideCoverage {
  concept_id: string;
  path: string;
  class: string;
  class_iri?: string;
  status: string;
}

export interface TreeNode {
  iri: string;
  curie: string;
  label?: string | null;
  children: TreeNode[];
  /** A node with several parents lists its children at its first occurrence only. */
  repeated?: boolean;
}

export interface OntologyResponse {
  namespace: string;
  /** The bundle's ontology registry is unreadable; `coverage` is then `null`. */
  error?: string | null;
  ontologies: OntologyInfo[];
  mappings: OntologyMapping[];
  coverage: {
    coverage_pct: number;
    unmapped_count: number;
    types: TypeCoverage[];
    overrides: OverrideCoverage[];
  } | null;
  trees: { owl: TreeNode[]; skos: TreeNode[] };
}

export interface SearchHit extends ConceptItem {
  score: number;
}

export interface SearchResponse {
  query: string;
  namespace?: string | null;
  results: SearchHit[];
  count: number;
}
