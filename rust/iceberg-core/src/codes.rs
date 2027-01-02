/// One way a rule fires. `rule` and `code` are permanent: agents and docs key on them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Code {
    pub rule: &'static str,
    pub code: &'static str,
    pub severity: &'static str,
}

macro_rules! codes {
    ($($name:ident = $rule:literal $code:literal $severity:literal;)*) => {
        $(pub(crate) const $name: Code = Code { rule: $rule, code: $code, severity: $severity };)*
        /// Every diagnostic the validator and `apply_allows` can emit, with its default severity.
        pub const CODES: &[Code] = &[$($name),*];
    };
}

codes! {
    PROVENANCE_CEILING = "E1_TRUST_VIOLATION" "provenance-above-ceiling" "error";
    PROVENANCE_DOWNGRADE = "E1_TRUST_VIOLATION" "provenance-downgrade" "error";
    VISIBILITY_LOWERED = "E1_TRUST_VIOLATION" "visibility-lowered" "error";
    MEMORY_UNGROUNDED = "E1_TRUST_VIOLATION" "memory-replaced-ungrounded" "error";
    MEMORY_COMMITTED = "E1_TRUST_VIOLATION" "memory-committed" "error";
    ANACHRONY_UNCONFIRMED = "E1_TRUST_VIOLATION" "anachrony-unconfirmed" "error";
    PROTECTED_REMOVED = "E1_TRUST_VIOLATION" "protected-record-removed" "error";
    KEEP_UNAUTHORED = "E1_TRUST_VIOLATION" "keep-unauthored" "error";
    CANNOT_SUPPRESS_ERROR = "E1_TRUST_VIOLATION" "cannot-suppress-error" "error";
    SPAN_INVALID = "E2_INVALID_SPAN" "span-invalid" "error";
    SPAN_QUOTE_MISSING = "R11_SPAN_QUOTE" "span-quote-missing" "warning";
    SPAN_QUOTE_AMBIGUOUS = "R11_SPAN_QUOTE" "span-quote-ambiguous" "warning";
    INTERVAL_INVERTED = "E3_INVALID_INTERVAL" "interval-inverted" "error";
    ID_DUPLICATED = "E4_KIND_IMMUTABILITY" "id-in-two-maps" "error";
    KIND_CHANGED = "E4_KIND_IMMUTABILITY" "kind-changed" "error";
    RECORD_INVALID = "R1_DANGLING_REF" "record-invalid" "error";
    REF_MISSING = "R1_DANGLING_REF" "ref-missing" "error";
    REF_INACTIVE = "R1_DANGLING_REF" "ref-inactive" "error";
    REF_WRONG_KIND = "R1_DANGLING_REF" "ref-wrong-kind" "error";
    PREDECESSOR_UNUSABLE = "R1_DANGLING_REF" "predecessor-unusable" "error";
    CAUSAL_CYCLE = "R2_CAUSAL_CYCLE" "causal-cycle" "error";
    THREAD_CYCLE = "R2_CAUSAL_CYCLE" "thread-parent-cycle" "error";
    FRAME_CYCLE = "R2_CAUSAL_CYCLE" "frame-cycle" "error";
    PART_CYCLE = "R2_CAUSAL_CYCLE" "part-parent-cycle" "error";
    IMAGE_CYCLE = "R2_CAUSAL_CYCLE" "image-parent-cycle" "error";
    WANT_CYCLE = "R2_CAUSAL_CYCLE" "want-from-cycle" "error";
    PARALLEL_CYCLE = "R2_CAUSAL_CYCLE" "parallel-in-cycle" "error";
    WARRANT_CYCLE = "R2_CAUSAL_CYCLE" "warrant-cycle" "error";
    CAUSE_AFTER_EFFECT = "R3_TEMPORAL_PARADOX" "cause-after-effect" "error";
    SETUP_AFTER_PAYOFF = "R3_TEMPORAL_PARADOX" "setup-after-payoff" "error";
    PAYOFF_TARGET_EARLY = "R3_TEMPORAL_PARADOX" "payoff-target-before-setup" "warning";
    ANACHRONY_CONFIRMED = "R3_TEMPORAL_PARADOX" "anachrony-confirmed" "warning";
    PART_PAGES = "R3_TEMPORAL_PARADOX" "part-pages-clash" "warning";
    PLACE_CYCLE = "R4_SPATIAL_CYCLE_AND_MULTI_LOC" "place-cycle" "error";
    TWO_LOCATIONS = "R4_SPATIAL_CYCLE_AND_MULTI_LOC" "simultaneous-locations" "error";
    AGE_CLASH = "R14_AGES" "age-clash" "warning";
    AGE_UNCHECKED = "R14_AGES" "age-unchecked" "warning";
    DEAD_ACTOR = "R5_DEAD_ACTOR_ACTING" "dead-actor-acting" "error";
    LEAK_SECRET = "R6_EPISTEMIC_LEAK" "epistemic-leak-secret" "error";
    LEAK_UNOBSERVED = "R6_EPISTEMIC_LEAK" "epistemic-leak-unobserved" "error";
    BELIEF_ON_HIDDEN_SECRET = "R6_EPISTEMIC_LEAK" "belief-on-hidden-secret" "warning";
    STALE_BELIEF = "R7_STALE_DEPENDENCY" "stale-belief" "warning";
    STALE_DEPENDENT = "R7_STALE_DEPENDENCY" "stale-dependent" "warning";
    STALE_WARRANT = "R7_STALE_DEPENDENCY" "stale-warrant" "warning";
    SUPPRESSION_STALE = "R7_STALE_DEPENDENCY" "suppression-stale" "warning";
    REOPENABLE = "R7_REOPENABLE_BRANCH" "thread-reopenable" "warning";
    UNRESOLVED_REFUTATION = "R7_UNRESOLVED_CONTRADICTION" "unresolved-refutation" "warning";
    TWO_HOLDERS = "R8_DUPLICATE_UNIQUE_CUSTODY" "simultaneous-custody" "error";
    MISSING_MOVE = "R8_DUPLICATE_UNIQUE_CUSTODY" "unexplained-move" "warning";
    TWO_SUCCESSORS = "R9_DUPLICATE_SUCCESSOR" "duplicate-successor" "error";
    SUPERSESSION_CYCLE = "R9_SUPERSESSION_CYCLE" "supersession-cycle" "error";
    INVARIANT_RETCON = "R10_INVARIANT_RETCON" "invariant-retcon" "error";
    INVARIANT_UNGROUNDED = "R10_INVARIANT_RETCON" "invariant-ungrounded" "error";
    FACT_DECAYED = "R10_DECAY_CHECK" "fact-past-decay" "warning";
    FORBIDDEN_TAG = "F1_HARD_CONSTRAINT_BREACH" "forbidden-tag" "error";
    CONTRACT_BREACH = "F1_HARD_CONSTRAINT_BREACH" "contract-breach" "error";
    WAIVER_UNAUTHORED = "F1_HARD_CONSTRAINT_BREACH" "contract-waiver-unauthored" "error";
    COST_UNPAID = "F1_HARD_CONSTRAINT_BREACH" "cost-unpaid" "error";
    TWO_CONTROLLERS = "F2_EXCLUSIVE_CONTROL_CONFLICT" "overlapping-control" "error";
    LEADER_DEAD = "F3_DEAD_LEADER_OR_DISSOLVED_GROUP" "leader-dead" "error";
    GROUP_DISSOLVED = "F3_DEAD_LEADER_OR_DISSOLVED_GROUP" "group-dissolved" "error";
    WAIVER_UNFORESHADOWED = "F4_UNFORESHADOWED_WAIVER" "waiver-unforeshadowed" "warning";
    VOICE_OUT_OF_KNOWLEDGE = "R12_VOICE_KNOWLEDGE" "voice-out-of-knowledge" "warning";
    PART_SEEN_BY_ABSENT = "R13_PART_PERSPECTIVE" "part-seen-by-absent" "warning";
}
