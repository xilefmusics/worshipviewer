#!/usr/bin/env bash
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"

# Actix Web currently requires cookie 0.16. The affected PrivateJar API is
# compiled only with its private feature. Fail if that changes, and remove
# this exception when Actix can use a patched cookie release.
cookie_features="$(cd backend && cargo tree --locked --target all -e features -i cookie)"
if grep -q 'cookie feature "private"' <<< "$cookie_features"; then
  echo "error: cookie's private feature is enabled; RUSTSEC-2026-0594 requires remediation" >&2
  exit 1
fi

# Temporary exceptions for SurrealDB 3.x: 0454 is fixed in 4.0, while
# 0194/0195 come from its object_store 0.13 dependency on quick-xml 0.39.
backend_audit_ignores=(
  --ignore RUSTSEC-2026-0594 \
  --ignore RUSTSEC-2026-0454 \
  --ignore RUSTSEC-2026-0194 \
  --ignore RUSTSEC-2026-0195
)

# SurrealDB's wasm-only jsonwebtoken backend leaves curve25519-dalek 4.1.3
# in the all-target lockfile. Its AVX-512 backend is only available on nightly,
# and it is not present in the native backend target tree. Keep the native
# OpenID Connect dependency on patched curve25519-dalek 5.1.0 in backend/Cargo.lock
# and ignore RUSTSEC-2026-0620 only while those conditions hold.
rustc_version="$(rustc --version)"
rust_host="$(rustc -vV | sed -n 's/^host: //p')"
backend_native_tree="$(cd backend && cargo tree --locked --target "$rust_host")"
if [[ "$rustc_version" != *nightly* ]] &&
  grep -q 'curve25519-dalek v5\.1\.0' <<< "$backend_native_tree" &&
  ! grep -Eq 'curve25519-dalek v(4\.1\.3|5\.0\.0)' <<< "$backend_native_tree"; then
  backend_audit_ignores+=(--ignore RUSTSEC-2026-0620)
fi

(cd backend && cargo audit "${backend_audit_ignores[@]}")
(cd cli && cargo audit)
(cd shared && cargo audit)
(cd frontend/crates/chordlib-wasm && cargo audit)
