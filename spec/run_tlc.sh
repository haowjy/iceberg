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

echo "=== [1/5] TLC model check: LoroKBStore.tla ==="
run_tlc "$SPEC_DIR" LoroKBStore main

echo ""
echo "=== [2/5] TLC model check: LoroKBStoreNested.tla ==="
run_tlc "$SPEC_DIR" LoroKBStoreNested nested

echo ""
echo "=== [3/5] TLC mutation check: omit expected-frontier CAS ==="
check_mutation "$SPEC_DIR" LoroKBStoreBuggy buggy NoSilentClobber

echo ""
echo "=== [4/5] TLC mutation check: omit the invariant-record guard ==="
MUTANT="$TMP_META/without-invariant-guard"
mkdir "$MUTANT"
cp "$SPEC_DIR/LoroKBStore.cfg" "$MUTANT/"
# Remove only the transition guard, not the independent postcondition.
sed '/^    ELSE IF (oldRec\.invariant /d' "$SPEC_DIR/LoroKBStore.tla" > "$MUTANT/LoroKBStore.tla"
if cmp -s "$SPEC_DIR/LoroKBStore.tla" "$MUTANT/LoroKBStore.tla"; then
    echo "ERROR: invariant-record mutation did not remove the guard" >&2
    exit 1
fi
check_mutation "$MUTANT" LoroKBStore trust TrustBoundaryPreserved

echo ""
echo "=== [5/5] TLC mutation check: merge from the ancestor's last merged version ==="
check_mutation "$SPEC_DIR" LoroKBStoreStaleBase stale NoDroppedOneSidedEdits
