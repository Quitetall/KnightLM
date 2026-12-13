#!/usr/bin/env bash
# Build the RustyBrickChess frontend and deploy it into public/.
# Builds the size-optimized release wasm that installers ship. Set
# RBC_FRONTEND_DEV=1 for a faster, unoptimized build while iterating.
set -euo pipefail
HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
cd "$HERE"
# One word or none, left unquoted below; macOS bash 3.2 rejects an empty array under set -u.
RELEASE=--release
if [ "${RBC_FRONTEND_DEV:-}" = 1 ]; then RELEASE=; fi
echo "[1/2] cargo leptos build ${RELEASE:-(dev profile)}..."
cargo leptos build $RELEASE --frontend-only --cargo-locked
echo "[2/2] deploying..."
# cargo-leptos owns public/ and may remove the entrypoint, so copy it last
# and verify every file the browser needs before declaring success.
cp index.html public/index.html
rm -rf public/sounds
cp -r assets/sounds public/sounds
rm -rf public/styles public/fonts
cp -r styles public/styles
cp -r fonts public/fonts
test -s public/index.html
for f in pkg/rbc-frontend.js pkg/rbc-frontend.wasm; do
  if [ ! -s "public/$f" ]; then
    echo "MISSING public/$f"; exit 1
  fi
done
# cargo-leptos emits rbc-frontend.wasm; the JS loader asks for the _bg name.
# Move it EVERY time, so public/ and every bundle made from it hold one copy
# and the browser never runs a _bg file left by an older deploy.
mv -f public/pkg/rbc-frontend.wasm public/pkg/rbc-frontend_bg.wasm
test -s public/pkg/rbc-frontend_bg.wasm
echo "deployed: $(ls public/ | tr '\n' ' ')| pkg: $(ls public/pkg/ | tr '\n' ' ')"
