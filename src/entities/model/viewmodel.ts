/**
 * The tree's schema (v0.3) plus derived view types.
 *
 * `ScryModel`, `Node`, `Link`, `Claim`, `Source`, `SchemaProperty`
 * and `Kind` mirror the Rust types in `crates/scryer-core/src/c4_model/model.rs`,
 * so the derived tree the backend serves parses straight into them. The rest
 * are pure helpers over that shape: data-shape checks, the concern lens, id
 * minting for draft claims, and the immutable edits a pending write shows.
 */

export const SCRY_VERSION = "0.3" as const;

// --- Core enums --------------------------------------------------------------

export type Kind =
  | "person"
  | "system"
  | "container"
  | "component"
  | "symbol";

// --- Claims & code-level data --------------------------------------

export interface Claim {
  id: string;
  /** Verb-led business statement of accountability. No mechanism words.
   *  EARS-shaped (condition first, response last) and may carry display
   *  markup — `**bold**` on the keyword and response verb — which the UI
   *  renders and strips for comparison (rule 21; see `markup.tsx`). */
  statement: string;
  /** The cross-cutting concerns this claim speaks for: its test's trailing
   *  `[tags]` as kebab-case slugs, in order. Absent means core domain flow.
   *  Metadata beside the statement. Mirrors Rust `Claim.concerns`. */
  concerns?: string[];
  /** Why the behaviour is this one, as markdown: its test's doc after the
   *  claim. Derived; mirrors Rust `Claim.decisions`. */
  decisions?: string;
}

export interface SchemaProperty {
  label: string;
  description?: string;
  /** The declared type as written in the source. Mirrors Rust `SchemaProperty.ty`. */
  type?: string;
}

export interface Source {
  pattern: string;
  comment?: string;
}

export interface SourceLocation {
  pattern: string;
  /** Durable anchor: identifier resolved to a line range on demand. */
  symbol?: string;
  line?: number;
  endLine?: number;
}

// --- Nodes & links -----------------------------------------------------------

export interface Node {
  id: string;
  kind: Kind;
  name: string;
  parentId?: string;
  external?: boolean;
  /** What this node IS as software ("Payload 3.0", "PostgreSQL 16", "S3 Bucket"). */
  technology?: string;
  /** 1–2 sentence prose about what this node is. */
  description?: string;
  /** The architectural style this node's code actually follows
   *  ("hexagonal" | "library" | "feature-sliced" | "core-shell" | "pipeline" | a project
   *  style), declared on a container (a component may override). Absent
   *  when the code has no recognisable shape — that absence is the signal.
   *  Mirrors Rust `Node.style`. */
  style?: string;
  /** The layer this component plays inside its governing style — a fixed
   *  tag from the style's layer list, required under a styled container and
   *  absent otherwise; symbols inherit it. Mirrors Rust `Node.layer`. */
  layer?: string;
  claims?: Claim[];
  /** Field declarations, when this symbol defines a data shape; a React
   *  component's props. */
  properties?: SchemaProperty[];
  /** The ids of the claims whose tests exercise this symbol: the
   *  test's body names it, and it is defined in the test's file or a file the
   *  test imports. Derived; the claims stay on their component. Mirrors Rust
   *  `Node.exercised_by`. */
  exercisedBy?: string[];
  /** Optional lucide-react icon name override (frontend-only). */
  icon?: string;
  /** A fixed spot for this node on its parent's map surface (the node's
   *  center, in that surface's coordinate space). The app never sets one; a
   *  curated map (an export) does. Mirrors Rust `Node.position`. */
  position?: { x: number; y: number };
  /** A container declared dev tooling in structure.toml (`tooling = true`),
   *  or a component outside its container's source root (examples, benches):
   *  part of the codebase, not of the product, and held to no style. Mirrors
   *  Rust `Node.tooling`. */
  tooling?: boolean;
}

/** An architecture decision record: one file under `docs/decisions/`, what
 *  went wrong or was weighed (context), what was chosen (decision) and what
 *  that costs (consequences). It lives on the lowest node covering the files
 *  it applies to, and the nodes under it inherit it. Mirrors Rust
 *  `Decision`. */
export interface Decision {
  /** The file stem, e.g. `0007-swimmer-not-solid`. */
  id: string;
  /** Project-relative path of its file. */
  file: string;
  title: string;
  /** File globs it applies to. */
  applies: string[];
  context: string;
  decision: string;
  consequences: string;
  /** Its home node: the lowest node covering what it applies to; the system
   *  node when nothing matches. */
  nodeId: string;
  /** The innermost nodes holding the files it covers: a node below its home
   *  inherits it only when it holds one of these. */
  covers?: string[];
  /** Globs in `applies` that match no product file. */
  unmatched?: string[];
  /** The code it covers changed since it was last written or confirmed, or
   *  it was never checked against that code: it may no longer hold. */
  outdated?: boolean;
}

/** What a link between two styled nodes IS. Mirrors Rust `LinkKind`. */
export type LinkKind = "implements" | "calls" | "uses" | "depends";

export interface Link {
  id: string;
  src: string;
  dst: string;
  label: string;
  method?: string;
  /** Required inside a styled container; optional prose-only links remain
   *  legal at system and container level. Mirrors Rust `Link.kind`. */
  kind?: LinkKind;
  /** Declared in structure.toml, not read off the code. Mirrors Rust
   *  `Link.declared`. */
  declared?: boolean;
}

export interface ScryModel {
  version: typeof SCRY_VERSION;
  nodes: Node[];
  links: Link[];
  /** Keyed by **claim id** → line-precise locations (conformance
   *  numerator). Agent-produced and regenerable; never hand-authored. */
  sourceMap?: Record<string, SourceLocation[]>;
  /** Keyed by **claim id** → locations of the tests that back the
   *  claim (which tests are attached). A separate dimension from `sourceMap` —
   *  where a claim is implemented vs. which tests are attached. Same single-home
   *  layer rule. Agent-produced; never executed. */
  testMap?: Record<string, SourceLocation[]>;
  /** Keyed by **node id** → boundary globs (coverage denominator + extraction
   *  scope). Agent-produced and regenerable; never hand-authored. */
  boundaries?: Record<string, Source[]>;
  /** The project's architecture decision records. Absent when none. */
  decisions?: Decision[];
}

export function emptyModel(): ScryModel {
  return {
    version: SCRY_VERSION,
    nodes: [],
    links: [],
    sourceMap: {},
    boundaries: {},
  };
}

/**
 * A symbol that defines a data type — it declares fields and discharges no
 * behavior. Renders with the table affordance and (like the former `schema`
 * kind) hides its incoming links, which are typically too numerous to be
 * useful. A symbol carrying both properties and claims is not a pure
 * data shape and renders as a normal code node, and neither is a React
 * component, whose properties are its props.
 */
export function isDataShape(node: {
  properties?: SchemaProperty[];
  claims?: Claim[];
  technology?: string;
}): boolean {
  return (
    (node.properties?.length ?? 0) > 0 &&
    (node.claims?.length ?? 0) === 0 &&
    node.technology !== REACT_COMPONENT
  );
}

/** The technology the derivation gives a React function component, whose
 *  properties are its props, not a data shape's fields. Mirrors Rust
 *  `REACT_COMPONENT` in scryer-extract's derive. */
export const REACT_COMPONENT = "React component";

/** The anchors visible in the working view. Code-side mapping has a single
 *  home: the committed model owns every committed element's anchor; the plan
 *  overlays anchors only for the elements it *adds* (not yet committed, so they
 *  live in the draft until they fold in). Merging committed under the plan gives
 *  the effective map for display without the draft having to mirror committed —
 *  see the dedup invariant. Display-only: never written back to the plan. */
export function effectiveSourceMap(
  committed: ScryModel | null,
  working: ScryModel,
): Record<string, SourceLocation[]> {
  return { ...(committed?.sourceMap ?? {}), ...(working.sourceMap ?? {}) };
}

/** The attached tests visible in the working view — same single-home merge as
 *  {@link effectiveSourceMap}, for the attached-test dimension. Display-only. */
export function effectiveTestMap(
  committed: ScryModel | null,
  working: ScryModel,
): Record<string, SourceLocation[]> {
  return { ...(committed?.testMap ?? {}), ...(working.testMap ?? {}) };
}

// --- Concerns (the cross-cutting lens) ----------------------------------------

/** The standard concern vocabulary: slug → {description, icon}, for the
 *  glyph and tooltip a tagged claim shows. Presentation only — a concern is
 *  its claims' tag, and an unlisted slug shows the plain Tag glyph. The slugs
 *  match the tagging rule's vocabulary (Rust `claim_grammar::rules`). */
export const STANDARD_CONCERNS: ReadonlyMap<string, { description: string; icon: string }> =
  new Map([
    ["auth", { description: "Identity, authentication, and access control", icon: "Shield" }],
    ["persistence", { description: "Durable storage and retrieval of data", icon: "Database" }],
    [
      "failure-handling",
      { description: "Detecting, capturing, and recovering from failures", icon: "AlertTriangle" },
    ],
    ["idempotency", { description: "Making retries and duplicate deliveries safe", icon: "Repeat" }],
    [
      "validation",
      { description: "Checking inputs against expected shape and rules", icon: "CheckCircle" },
    ],
    [
      "observability",
      { description: "Logging, metrics, and tracing for runtime insight", icon: "Activity" },
    ],
    ["performance", { description: "Speed, capacity, and resource efficiency", icon: "Gauge" }],
    [
      "compliance",
      { description: "Satisfying external policy, legal, or platform rules", icon: "Scale" },
    ],
  ]);

/** The concerns the model's claims are tagged with, A to Z, each with how
 *  many claims carry it: the concern lens's options. A concern exists only
 *  as a claim's tag, so this is the whole vocabulary. */
export function modelConcerns(model: ScryModel): { slug: string; count: number }[] {
  const counts = new Map<string, number>();
  for (const n of model.nodes)
    for (const r of n.claims ?? [])
      for (const slug of r.concerns ?? []) counts.set(slug, (counts.get(slug) ?? 0) + 1);
  return [...counts]
    .sort(([a], [b]) => a.localeCompare(b))
    .map(([slug, count]) => ({ slug, count }));
}

/** Per-node subtree tally for one concern: node id → how many claims
 *  tagged `slug` speak for the node or anything beneath it. A claim speaks
 *  for the node it lives on and for each symbol its test exercises, so the
 *  lens also lights code a tagged claim runs from elsewhere; each claim
 *  counts once per subtree. Nodes with zero matches are absent —
 *  `counts.has(id)` IS the lens predicate ("does this concern live here?"). */
export function concernCounts(model: ScryModel, slug: string): Map<string, number> {
  const tagged = new Set<string>();
  const touched = new Map<string, string[]>(); // node id → tagged claim ids
  const touch = (nodeId: string, claimId: string) => {
    const ids = touched.get(nodeId) ?? [];
    ids.push(claimId);
    touched.set(nodeId, ids);
  };
  for (const node of model.nodes)
    for (const r of node.claims ?? [])
      if (r.concerns?.includes(slug)) {
        tagged.add(r.id);
        touch(node.id, r.id);
      }
  for (const node of model.nodes)
    for (const id of node.exercisedBy ?? []) if (tagged.has(id)) touch(node.id, id);

  // Roll each node's claims up its ancestor chain, as sets.
  const byId = new Map(model.nodes.map((n) => [n.id, n]));
  const claimsAt = new Map<string, Set<string>>();
  for (const [id, ids] of touched) {
    let cur: Node | undefined = byId.get(id);
    const seen = new Set<string>();
    while (cur && !seen.has(cur.id)) {
      seen.add(cur.id);
      const set = claimsAt.get(cur.id) ?? new Set<string>();
      for (const c of ids) set.add(c);
      claimsAt.set(cur.id, set);
      cur = cur.parentId ? byId.get(cur.parentId) : undefined;
    }
  }
  return new Map([...claimsAt].map(([id, set]) => [id, set.size]));
}

/** Per-node subtree tally of one concern's gaps: node id → lines in its
 *  subtree that serve `slug` with no `slug` claim stated where they are
 *  (`concernGaps` on each node's derived status). Absent means no gap. */
export function concernGapCounts(
  model: ScryModel,
  nodeStatus: Record<string, { concernGaps?: Record<string, number> }> | undefined,
  slug: string,
): Map<string, number> {
  const byId = new Map(model.nodes.map((n) => [n.id, n]));
  const out = new Map<string, number>();
  for (const [id, status] of Object.entries(nodeStatus ?? {})) {
    const lines = status.concernGaps?.[slug] ?? 0;
    if (lines === 0) continue;
    let cur: Node | undefined = byId.get(id);
    const seen = new Set<string>();
    while (cur && !seen.has(cur.id)) {
      seen.add(cur.id);
      out.set(cur.id, (out.get(cur.id) ?? 0) + lines);
      cur = cur.parentId ? byId.get(cur.parentId) : undefined;
    }
  }
  return out;
}

export function updateNode(
  model: ScryModel,
  nodeId: string,
  patch: Partial<Node>,
): ScryModel {
  return {
    ...model,
    nodes: model.nodes.map((n) => (n.id === nodeId ? { ...n, ...patch } : n)),
  };
}

// --- ID generation -----------------------------------------------------------

// Ids are `<prefix>-<6 random chars>` — the backend's `mint_id` twin. They
// used to be `<prefix>-<max+1>`, which two branches or sessions minting
// against the same snapshot are guaranteed to repeat. A random draw checked
// against every id in sight makes parallel minting safe with no coordination.
// Older sequential ids stay valid: an id is only ever compared for equality.
const ID_ALPHABET = "0123456789abcdefghjkmnpqrstvwxyz";
const ID_SUFFIX_LEN = 6;

function drawSuffix(): string {
  const bytes = new Uint8Array(ID_SUFFIX_LEN);
  if (typeof crypto !== "undefined" && crypto.getRandomValues) crypto.getRandomValues(bytes);
  else for (let i = 0; i < bytes.length; i++) bytes[i] = Math.floor(Math.random() * 256);
  let out = "";
  for (const b of bytes) out += ID_ALPHABET[b & 31];
  return out;
}

/** Mint `<prefix>-<suffix>`, redrawing until it is in none of `existing`. */
export function mintId(prefix: string, existing: Iterable<string>): string {
  const taken = new Set(existing);
  for (;;) {
    const id = `${prefix}-${drawSuffix()}`;
    if (!taken.has(id)) return id;
  }
}

// Claim ids are unique model-wide, so a draft claim's id clears every node's
// claims in every layer. `draft` covers editor rows not yet written.
export function nextClaimId(
  draft: Claim[],
  ...models: (ScryModel | null | undefined)[]
): string {
  const ids = draft.map((r) => r.id);
  for (const m of models) {
    if (!m) continue;
    for (const n of m.nodes) for (const r of n.claims ?? []) ids.push(r.id);
  }
  return mintId("resp", ids);
}
