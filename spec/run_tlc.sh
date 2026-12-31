#!/usr/bin/env bash
set -euo pipefail

SPEC_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
TLA_JAR="${TLA2TOOLS_JAR:-$HOME/.local/share/tla/tla2tools.jar}"

if [[ ! -f "$TLA_JAR" ]]; then
    echo "ERROR: tla2tools.jar not found at $TLA_JAR" >&2
    echo "Set TLA2TOOLS_JAR or download from https://github.com/tlaplus/tlaplus/releases" >&2
    exit 1
fi

TMP_META="$(mktemp -d /tmp/iceberg-tlc-XXXXXX)"
trap 'rm -rf "$TMP_META"' EXIT

run_tlc() {
    local dir=$1 module=$2 meta=$3
    java -XX:+UseParallelGC -cp "$TLA_JAR" tlc2.TLC \
        -workers auto -noGenerateSpecTE -metadir "$TMP_META/$meta" \
        -config "$dir/$module.cfg" "$dir/$module.tla"
}

check_mutation() {
    local dir=$1 module=$2 meta=$3 invariant=$4 out
    if out=$(run_tlc "$dir" "$module" "$meta" 2>&1); then
        echo "ERROR: Expected $invariant to fail, but TLC passed!" >&2
        exit 1
    fi
    if ! grep -Fxq "Error: Invariant $invariant is violated." <<<"$out"; then
        echo "ERROR: TLC failed, but did not report $invariant violation:" >&2
        echo "$out" >&2
        exit 1
    fi
    grep -E '^Error: Invariant |^State [0-9]+:|states generated,|^Finished in ' <<<"$out"
}

# Remove only the transition guard, not the independent postcondition.
check_without_guard() {
    local guard=$1 module=$2 name=$3 mutant="$TMP_META/$3"
    mkdir "$mutant"
    cp "$SPEC_DIR/$module".* "$mutant/"
    sed "$guard" "$SPEC_DIR/LoroKBStore.tla" > "$mutant/LoroKBStore.tla"
    if cmp -s "$SPEC_DIR/LoroKBStore.tla" "$mutant/LoroKBStore.tla"; then
        echo "ERROR: $name did not remove the guard" >&2
        exit 1
    fi
    check_mutation "$mutant" "$module" "$name-states" TrustBoundaryPreserved
}

echo "=== [1/7] TLC model check: LoroKBStore.tla ==="
run_tlc "$SPEC_DIR" LoroKBStore main

echo ""
echo "=== [2/7] TLC model check: LoroKBStoreNested.tla ==="
run_tlc "$SPEC_DIR" LoroKBStoreNested nested

echo ""
echo "=== [3/7] TLC model check: LoroKBStoreVisibility.tla ==="
run_tlc "$SPEC_DIR" LoroKBStoreVisibility visibility

echo ""
echo "=== [4/7] TLC mutation check: omit expected-frontier CAS ==="
check_mutation "$SPEC_DIR" LoroKBStoreBuggy buggy NoSilentClobber

echo ""
echo "=== [5/7] TLC mutation check: omit the invariant-record guard ==="
check_without_guard '/^    ELSE IF (oldRec\.invariant /d' LoroKBStore without-invariant-guard

echo ""
echo "=== [6/7] TLC mutation check: omit the visibility guard ==="
check_without_guard '/((oldRec\.guarded => /d' LoroKBStoreVisibility without-visibility-guard

echo ""
echo "=== [7/7] TLC mutation check: merge from the ancestor's last merged version ==="
check_mutation "$SPEC_DIR" LoroKBStoreStaleBase stale NoDroppedOneSidedEdits
