#!/bin/sh
# Ce qu'il faut compiler depuis le dernier tag vX.Y.Z. Affiche deux lignes « kiosk=true|false » et « app=true|false ».
#   kiosk : le code de la borne ou du cœur métier a changé (ou la CI de release elle-même).
#   app   : n'importe quoi sauf la documentation et les outils (la borne y est embarquée : borne changée ⇒ appli recompilée).
# Sans tag (première release) ou tag introuvable : tout est compilé.
set -eu
last=$(git describe --tags --abbrev=0 --match 'v[0-9]*' 2>/dev/null || true)
if [ -z "$last" ]; then
  printf 'kiosk=true\napp=true\n'
  exit 0
fi
files=$(git diff --name-only "$last" HEAD)
kiosk=false
app=false
for f in $files; do
  case "$f" in
    crates/*|Cargo.toml|Cargo.lock|.github/workflows/release.yml|tools/set_version.sh)
      kiosk=true; app=true ;;
    *.md|docs/*|tools/*|fixtures/*|.github/*|.gitignore|LICENSE*) ;;
    *) app=true ;;
  esac
done
printf 'kiosk=%s\napp=%s\n' "$kiosk" "$app"
