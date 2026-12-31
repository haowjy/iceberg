/** Record ID to the record as a JSON string. Leave out maps you don't use. */
export interface KbMaps {
  nodes?: Record<string, string>;
  edges?: Record<string, string>;
  deliveries?: Record<string, string>;
  beliefs?: Record<string, string>;
  reader?: Record<string, string>;
  signals?: Record<string, string>;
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
  branch_id?: string;
  /** The most trusted provenance this writer may claim. Default `model_inferred`. */
  max_provenance?: Provenance;
  allow_trust_override?: boolean;
  allow_formal_spec_write?: boolean;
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

/** `@reviewed-at`, or its alias `@covers`. */
export interface ReviewedAtDirective extends SourceLocation {
  page: number | null;
  records: string | null;
  /** Label and hash of each paragraph, in the order written. */
  paragraphs: [label: string, hash: string][];
}

/** `@allow(...)`: accepts one warning until `target` or a record in `refs` changes. */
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
  stamps: ReviewedAtDirective[];
  allows: AllowDirective[];
  errors: ParseDiagnostic[];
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
