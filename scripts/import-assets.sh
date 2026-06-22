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

# Dados de definição (oráculo de vocabulário — ver docs/decisions/0003-vic2-game-data.md).
# São Clausewitz/CSV em CP1252, leves; decodificam os números mágicos do save.
# Também proprietários da Paradox: ficam no .gitignore, fora de releases públicos.
mkdir -p "$DEST/gamedata/common" "$DEST/gamedata/map" "$DEST/gamedata/localisation"
for f in governments goods ideologies issues cultures religion pop_types cb_types countries; do
  cp -f "$GAME/common/$f.txt" "$DEST/gamedata/common/" 2>/dev/null || echo "  aviso: common/$f.txt ausente" >&2
done
cp -f "$GAME/map/definition.csv" "$DEST/gamedata/map/" 2>/dev/null || echo "  aviso: map/definition.csv ausente" >&2
cp -f "$GAME"/localisation/*.csv "$DEST/gamedata/localisation/" 2>/dev/null || true

echo "OK: assets importados para $DEST"
echo "  backgrounds: $(ls "$DEST/backgrounds" | wc -l) | flags: $(ls "$DEST/flags" | wc -l)"
echo "  gamedata: $(ls "$DEST/gamedata/common" | wc -l) defs | $(ls "$DEST/gamedata/localisation" | wc -l) localisation csv"
