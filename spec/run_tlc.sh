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

echo "=== [1/2] TLC model check: LoroKBStore.tla ==="
java -XX:+UseParallelGC -cp "$TLA_JAR" tlc2.TLC \
    -workers auto \
    -noGenerateSpecTE \
    -metadir "$TMP_META/main" \
    -config "$SPEC_DIR/LoroKBStore.cfg" \
    "$SPEC_DIR/LoroKBStore.tla"

echo ""
echo "=== [2/2] TLC mutation check: LoroKBStoreBuggy.tla (expected to FAIL with NoSilentClobber) ==="
set +e
MUT_OUT=$(java -XX:+UseParallelGC -cp "$TLA_JAR" tlc2.TLC \
    -workers auto \
    -noGenerateSpecTE \
    -metadir "$TMP_META/buggy" \
    -config "$SPEC_DIR/LoroKBStoreBuggy.cfg" \
    "$SPEC_DIR/LoroKBStoreBuggy.tla" 2>&1)
MUT_RC=$?
set -e

if [[ $MUT_RC -eq 0 ]]; then
    echo "ERROR: Expected LoroKBStoreBuggy.tla to fail invariant check, but TLC passed!" >&2
    exit 1
fi

if ! grep -q "Invariant NoSilentClobber is violated" <<<"$MUT_OUT"; then
    echo "ERROR: TLC failed, but did not report NoSilentClobber violation:" >&2
    echo "$MUT_OUT" >&2
    exit 1
fi

echo "PASS: TLC caught intentional CAS bug (Invariant NoSilentClobber is violated)."
