/** Record ID to the record as a JSON string. Leave out maps you don't use. */
export interface KbMaps {
  nodes?: Record<string, string>;
  edges?: Record<string, string>;
  deliveries?: Record<string, string>;
  beliefs?: Record<string, string>;
  reader?: Record<string, string>;
  signals?: Record<string, string>;
  sayings?: Record<string, string>;
  plays?: Record<string, string>;
}

/** `fiction` (the default) adds the story rules to `core`. */
export type Pack = "core" | "fiction";
export type HistoricalStatus = "rejected" | "shelved" | "superseded";
export type Provenance =
  | "from_memory"
  | "reader_assumed"
  | "model_inferred"
  | "text_explicit"
  | "author_stated";

export interface CommitContext {
  /** The most trusted provenance this writer may claim. Default `model_inferred`. */
  max_provenance?: Provenance;
  allow_trust_override?: boolean;
  allow_anachrony_exemption?: boolean;
}

export interface ValidateOptions {
  pack?: Pack;
  source_texts?: Record<string, string>;
  historical_status?: Record<string, HistoricalStatus>;
  changed_seeds?: string[];
}

export interface TransactionOptions {
  context?: CommitContext;
  pack?: Pack;
  source_texts?: Record<string, string>;
  op_indices?: Record<string, number>;
  historical_status?: Record<string, HistoricalStatus>;
}

export interface MergeOptions {
  context?: CommitContext;
  pack?: Pack;
  source_texts?: Record<string, string>;
}

export interface DiagnosticCode {
  rule_id: string;
  code: string;
  severity: string;
}

export interface Diagnostic extends DiagnosticCode {
  subject_id: string;
  op_index: number | null;
  field: string | null;
  actual_kind: string | null;
  expected_kinds: string[];
  witness_ids: string[];
  message: string;
  /** What to change to fix it. */
  advice: string | null;
}

export interface SourceLocation {
  file: string;
  /** Counted from 1. */
  line: number;
}

/** One reader-visible paragraph, numbered by its real lines in the file. */
export interface Paragraph {
  label: string;
  line: number;
  end_line: number;
  hash: string;
  text: string;
}

/** The paragraph a hidden `<!-- ikb` record without explicit `spans` belongs to. */
export interface Passage {
  file: string;
  line: number;
  end_line: number;
  paragraph: string;
  hash: string;
  quote: string;
}

/** `@allow(...)`: suppresses one warning until `target` or a record in `refs` changes. */
export interface AllowDirective extends SourceLocation {
  code: string;
  target: string;
  refs: string[];
  hash: string;
  by: "author" | "agent";
  reason: string;
}

export interface ParseDiagnostic extends SourceLocation {
  rule_id: string;
  code: string;
  message: string;
  advice: string;
}

export interface ParseResult {
  /** Not yet checked against the schema: pass it to `validate`. A line with an error adds nothing. */
  maps: Required<KbMaps>;
  /** Where each record was written, by ID. */
  locations: Record<string, SourceLocation>;
  /** Paragraph attachments for hidden `<!-- ikb` records without explicit `spans`, by ID. */
  passages: Record<string, Passage>;
  allows: AllowDirective[];
  errors: ParseDiagnostic[];
}

export interface PassageOptions {
  canon_only?: boolean;
  detail?: Detail;
  /** 1 to 15, the default. */
  limit?: number;
}

export interface PassageRecord {
  id: string;
  kind: string;
  rendered: string;
  canon_status: KbRecord["canon_status"];
  at: SourceLocation;
  also_at: SourceLocation[];
  defined_at: SourceLocation;
}

export interface ConnectedRecord {
  id: string;
  kind: string;
  rendered: string;
  via: string[];
  canon_status: KbRecord["canon_status"];
  at: SourceLocation;
  also_at: SourceLocation[];
  has_passage: boolean;
}

export interface PassageReport {
  file: string;
  line: number | null;
  paragraph: string | null;
  preview: string | null;
  records: PassageRecord[];
  connected: ConnectedRecord[];
  total_records: number;
  total_connected: number;
  truncated: boolean;
  omitted: number;
}

export interface AllowedDiagnostic {
  diagnostic: Diagnostic;
  allow: AllowDirective;
}

export interface AllowResult {
  active: Diagnostic[];
  suppressed: AllowedDiagnostic[];
  /** Each `@allow` that does not hold, and what `active` says about it. */
  refused: AllowedDiagnostic[];
}

export interface ValidationResponse {
  abi_version: number;
  diagnostics: Diagnostic[];
}

export interface TransactionResult {
  ok: boolean;
  new_errors: Diagnostic[];
  pre_existing_errors: Diagnostic[];
  warnings: Diagnostic[];
  all_diagnostics: Diagnostic[];
}

export interface MergeConflict {
  kind: string;
  map_name: string;
  record_id: string;
  target_json: string | null;
  branch_json: string | null;
  base_json: string | null;
  message: string;
}

export interface MergePlan {
  ok: boolean;
  merged_maps: Required<KbMaps>;
  conflicts: MergeConflict[];
  validation: TransactionResult;
}

export type ContentRating = "general" | "teen" | "mature" | "explicit";

export interface PovOptions {
  as_of_story?: number;
  as_of_page?: number;
  canon_only?: boolean;
  /** With a cutoff, also show what has no date to compare with it. */
  include_undated_reveals?: boolean;
  /** Records rated above this keep their structure and lose their prose. */
  max_content_rating?: ContentRating;
  /** Framed tale (an Event with a `teller`) to read from inside. */
  inside?: string;
}

export interface ReaderOptions extends Omit<PovOptions, "as_of_page"> {
  /** Quote the records dated on or before the page. */
  include_quotes?: boolean;
}

/** Who is looking. An `author` sees everything, secrets included. */
export type ProjectionKey =
  | ({ mode: "author" } & PovOptions)
  | ({ mode: "pov"; pov_char_id: string } & PovOptions)
  | ({ mode: "reader"; as_of_page: number } & ReaderOptions);

export interface SourceSpan {
  doc_id: string;
  quote?: string;
}

/** A record with every field, defaults included. The fields beyond these depend on its kind. */
export interface KbRecord {
  id: string;
  canon_status: "committed" | "tentative" | "hypothetical" | "shelved" | "rejected";
  content_rating: ContentRating;
  provenance: Provenance;
  spans: SourceSpan[];
  [field: string]: unknown;
}

export type NodeKind =
  | "Char"
  | "Place"
  | "Object"
  | "Event"
  | "Thread"
  | "Fact"
  | "Group"
  | "Constraint"
  | "Part"
  | "Scheme"
  | "Parallel"
  | "Want"
  | "Expectation"
  | "Voice"
  | "Image"
  | "Problem";

export interface EdgeRecord extends KbRecord {
  src: string;
  rel: string;
  /** One target ID, or two or more IDs required together. */
  dst: string | string[];
  props?: Record<string, unknown>;
}

/** Records by ID. */
export interface Snapshot {
  locations?: Record<string, string>;
  nodes: Record<string, KbRecord & { kind: NodeKind }>;
  edges: Record<string, EdgeRecord>;
  deliveries: Record<string, KbRecord>;
  beliefs: Record<string, KbRecord>;
  reader_assertions: Record<string, KbRecord>;
  signals: Record<string, KbRecord>;
  sayings: Record<string, KbRecord>;
  /** Only present for an author with at least one playing in the snapshot. */
  plays?: Record<string, KbRecord>;
}

export type RecordKind = NodeKind | "Edge" | "Delivery" | "Belief" | "Reader" | "Signal" | "Saying" | "Play";

export interface FindOptions {
  kinds?: RecordKind[];
  /** 1 to 15, the default. */
  limit?: number;
  offset?: number;
}

export interface FoundRecords {
  records: { canon_status: KbRecord["canon_status"]; id: string; kind: RecordKind; label: string }[];
  /** Whether more records of this view match after these. */
  truncated: boolean;
}

export type SliceName =
  | "what_knows"
  | "sightlines"
  | "open_setups"
  | "needs_plant"
  | "readiness"
  | "reader_knows"
  | "trace_back"
  | "trace_forward"
  | "relations"
  | "shape"
  | "questions"
  | "tales"
  | "scheme"
  | "wants"
  | "expectations"
  | "needs"
  | "parallels"
  | "without"
  | "problems"
  | "voice"
  | "image"
  | "told";

/** `full` is Line-DSL; the others are for reading only. */
export type Detail = "full" | "compact" | "names_only";

export interface SliceOptions extends PovOptions {
  /** Whose view to read: the author's by default. `needs_plant`, `readiness`, `shape`, `questions`, `tales`, `scheme`, `wants`, `expectations`, `needs`, `parallels`, `without`, `problems`, `voice`, `image` and `told` are for the author only. */
  mode?: "author" | "pov" | "reader";
  /** The character, in `pov` mode. */
  pov_char_id?: string;
  /** `sightlines`, `trace_back` and `trace_forward`: 0 to 4. */
  max_hops?: number;
  /** `relations`: only edges of this relation, or whose props name this kind. */
  kind?: string;
  /** `open_setups`: `promised` by default. For the author only. */
  commitment?: "promised" | "ambient" | "dropped" | "all";
  /** `needs_plant`: only Threads that need their plant by this page. */
  before_page?: number;
  detail?: Detail;
  /** 1 to 15 (default 15), except trace_forward: any positive count, default all. */
  limit?: number;
}

export interface SliceReport {
  slice: SliceName;
  /** Record IDs in selection order, after applying the limit. */
  order: string[];
  truncated: boolean;
  counts: { [K in keyof Snapshot]: number };
  totals: Record<string, number>;
  /** What the slice worked out about the records it returns, by record ID. */
  notes: Record<string, Record<string, unknown>>;
  dsl: string;
}

export interface MermaidOptions {
  view?: "cluster" | "causal" | "dynamics";
  /** Draw only what lies within `hops` (2) of this node. */
  center_id?: string;
  hops?: number;
  /** 35 by default. */
  max_nodes?: number;
  direction?: "LR" | "TD";
  pack?: Pack;
}
