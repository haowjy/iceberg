"""Bounded formal checks over a projected snapshot.

Downstream runtimes (e.g. `writing-assistant`'s `character_sim/ledger.py`) import `schema` and `executor` through this package,
so it must never import `runner`. Import `runner` directly to verify something.
"""
