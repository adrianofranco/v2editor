#!/usr/bin/env bash
# Importa a arte do jogo Victoria 2 para `assets/` (ver assets/README.md).
# Uso: scripts/import-assets.sh [CAMINHO_DA_INSTALACAO_VIC2]
set -euo pipefail

GAME="${1:-/run/media/adrianofranco/7503666A70DEE518/SteamLibrary/steamapps/common/Victoria 2}"
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
DEST="$ROOT/assets"

if [[ ! -d "$GAME" ]]; then
  echo "erro: instalação não encontrada em: $GAME" >&2
  echo "passe o caminho como argumento." >&2
  exit 1
fi

mkdir -p "$DEST/backgrounds" "$DEST/icon" "$DEST/flags"

cp -f "$GAME/load_bg.jpg"   "$DEST/backgrounds/"
cp -f "$GAME/Victoria2.ico" "$DEST/icon/"
cp -f "$GAME"/gfx/flags/*.tga "$DEST/flags/"

# Backgrounds DDS (opcional): copiados como estão; converter p/ PNG antes do egui.
if [[ -d "$GAME/gfx/loadingscreens" ]]; then
  mkdir -p "$DEST/backgrounds/loadingscreens"
  cp -f "$GAME"/gfx/loadingscreens/*.dds "$DEST/backgrounds/loadingscreens/" 2>/dev/null || true
fi

echo "OK: assets importados para $DEST"
echo "  backgrounds: $(ls "$DEST/backgrounds" | wc -l) | flags: $(ls "$DEST/flags" | wc -l)"
