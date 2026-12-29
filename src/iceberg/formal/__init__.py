"""Bounded formal checks over a projected snapshot.

The runtime (`character_sim/ledger.py`) imports `schema` and `executor` through this package,
so it must never import `runner`. Import `runner` directly to verify something.
"""
