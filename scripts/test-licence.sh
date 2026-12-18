#!/bin/sh
# Test de bout en bout du module licence contre un vrai serveur de licences KORXIA lancé en local.
# Usage : scripts/test-licence.sh /chemin/vers/korxia-serveur-licences
set -eu
SERVEUR="${1:?chemin du dépôt korxia-serveur-licences}"
ICI="$(cd "$(dirname "$0")/.." && pwd)"
T="$(mktemp -d)"; PORT=18799
trap 'kill "$PID" 2>/dev/null || true; rm -rf "$T"' EXIT
python3 -c "import secrets;print(secrets.token_urlsafe(32))" > "$T/admin_secret"
export KORXIA_LICENSES_DATA="$T/data" KORXIA_ADMIN_SECRET_FILE="$T/admin_secret" KORXIA_ADMIN_CONSOLE=0 \
       KORXIA_ALLOWED_HOSTS="127.0.0.1,localhost" KORXIA_INTERNAL_TOKEN="$(python3 -c "import secrets;print(secrets.token_urlsafe(48))")"
mkdir -p "$T/data"
PYTHONPATH="$SERVEUR/src" "$SERVEUR/.venv/bin/uvicorn" korxia_server.run:app --host 127.0.0.1 --port $PORT > "$T/server.log" 2>&1 &
PID=$!
for i in 1 2 3 4 5 6 7 8 9 10; do curl -sf "http://127.0.0.1:$PORT/health" >/dev/null && break; sleep 1; done
python3 "$ICI/scripts/prepare_licence_test.py" "http://127.0.0.1:$PORT" > "$T/env.sh"
. "$T/env.sh"
cd "$ICI/src-tauri" && cargo test -- --include-ignored
