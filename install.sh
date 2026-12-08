#!/usr/bin/env bash
# Instala o pacote de assets (elitex) e compila/instala o mod nativo (elitex_core)
# em uma instância do Horizon Launcher.
# Uso: ./install.sh <nome-da-instancia> [versao-horizon]
set -euo pipefail

INSTANCE="${1:-}"
HORIZON_VERSION="${2:-}"

if [ -z "$INSTANCE" ]; then
  echo "Uso: $0 <nome-da-instancia-horizon> [versao-horizon]"
  echo "Exemplo: $0 elite-x-dev"
  echo "Exemplo com versão específica: $0 elite-x-dev nightly-2026-12-06-11cd443"
  exit 1
fi

ROOT="$(cd "$(dirname "$0")" && pwd)"
if [ "$INSTANCE" = "horizon" ]; then
  INST_DIR="${HOME}/.local/share/horizon"
else
  INST_DIR="${HOME}/.local/share/horizon/instances/${INSTANCE}"
fi

if [ ! -d "$INST_DIR" ]; then
  echo "Erro: instância '${INSTANCE}' não encontrada em ${INST_DIR}"
  echo "Crie uma instância primeiro com: horizon-launcher instance create \"${INSTANCE}\""
  exit 1
fi

MODS_DIR="${INST_DIR}/horizon-mods"
MODS_TXT="${INST_DIR}/horizon-mods.txt"
ASSETS_URL="https://github.com/Ghost-cpu-lab/elitex-horizon/releases/download/v0.1.0/elitex-6.1.0.hmod"
ASSETS_FILE=""

for candidate in \
  "$ROOT/dist/elitex-6.1.0.hmod" \
  "$ROOT/elitex-6.1.0.hmod" \
  "${HOME}/Downloads/elitex-6.1.0.hmod"
do
  if [ -f "$candidate" ]; then
    ASSETS_FILE="$candidate"
    break
  fi
done

mkdir -p "$MODS_DIR"

if [ -z "$ASSETS_FILE" ]; then
  echo "[DOWNLOAD] elitex-6.1.0.hmod não encontrado localmente. Baixando da Release v0.1.0..."
  mkdir -p "$ROOT/dist"
  ASSETS_FILE="$ROOT/dist/elitex-6.1.0.hmod"
  if ! curl -fL --progress-bar "$ASSETS_URL" -o "$ASSETS_FILE"; then
    rm -f "$ASSETS_FILE"
    echo "[ERRO] Falha ao baixar elitex-6.1.0.hmod."
    echo "Baixe manualmente em https://github.com/Ghost-cpu-lab/elitex-horizon/releases ou gere com tools/build_port.py."
    exit 1
  fi
fi

cp "$ASSETS_FILE" "$MODS_DIR/elitex.hmod"
echo "[OK] Instalado $MODS_DIR/elitex.hmod"

touch "$MODS_TXT"
for key in mod.elitex mod.elitex_core; do
  if grep -q "^${key}:" "$MODS_TXT"; then
    sed -i "s/^${key}:.*/${key}:true/" "$MODS_TXT"
  else
    echo "${key}:true" >> "$MODS_TXT"
  fi
done

BUILD_ARGS=(native-build "$ROOT/native" --instance "$INSTANCE" --trust-native-code)
if [ -n "$HORIZON_VERSION" ]; then
  BUILD_ARGS+=(--version "$HORIZON_VERSION")
fi

echo "[BUILD] Compilando e instalando elitex_core na instância '${INSTANCE}'..."
if ! horizon-launcher "${BUILD_ARGS[@]}"; then
  echo ""
  echo "[DICA] Se o erro mencionar 'mod tools ... aren't ready yet' (versão -mirror), rode especificando a versão oficial:"
  echo "  $0 ${INSTANCE} nightly-2026-12-06-11cd443"
  exit 1
fi

echo "[OK] Elite X Quality Guns instalado e pronto na instância '${INSTANCE}'!"
