#!/bin/sh
# Intègre une nouvelle version du fichier SCHÉMALIO (livrée par ChatGPT) dans l'application.
# Usage : sh scripts/mettre-a-jour-html.sh "/chemin/vers/SCHEMALIO_V3.9.12_2026-12-20.html"
# Le fichier est copié TEL QUEL dans web/index.html. Aucune retouche.
set -e
SRC="$1"
[ -f "$SRC" ] || { echo "Fichier introuvable : $SRC"; exit 1; }
grep -qi '<html' "$SRC" || { echo "Ce n'est pas un fichier HTML."; exit 1; }
VERSION=$(grep -o "APP_VERSION='[^']*'" "$SRC" | head -1 | cut -d"'" -f2)
[ -n "$VERSION" ] || { echo "Version introuvable dans le fichier (APP_VERSION)."; exit 1; }
grep -q 'KORXIA_DESKTOP' "$SRC" || echo "ATTENTION : le point de branchement KORXIA_DESKTOP a disparu de cette version."
grep -q 'function browserDownload' "$SRC" || echo "ATTENTION : browserDownload a disparu : vérifier « Enregistrer sous »."
grep -q 'if(window.pdfjsLib)return window.pdfjsLib' "$SRC" || echo "ATTENTION : le chargement du lecteur PDF a changé : vérifier l'import PDF hors ligne."
cd "$(dirname "$0")/.."
cp "$SRC" web/index.html
# La version de l'application suit celle de SCHÉMALIO.
node -e "
const fs=require('fs');const v=process.argv[1];
for (const f of ['package.json','src-tauri/tauri.conf.json']){const j=JSON.parse(fs.readFileSync(f));j.version=v;fs.writeFileSync(f,JSON.stringify(j,null,2)+'\n');}
const c='src-tauri/Cargo.toml';fs.writeFileSync(c,fs.readFileSync(c,'utf8').replace(/^version = \".*\"/m,'version = \"'+v+'\"'));
" "$VERSION"
printf 'Source : %s\nVersion : %s\nSHA-256 : %s\n' "$(basename "$SRC")" "$VERSION" "$( (sha256sum web/index.html 2>/dev/null || shasum -a 256 web/index.html) | cut -d' ' -f1)" > web/SOURCE.txt
echo "SCHÉMALIO $VERSION intégré."
cat web/SOURCE.txt
