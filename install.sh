#!/usr/bin/env bash
# Instala o pacote único (elitex-0.3.2.hmod) em uma instância do Horizon Launcher.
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

NATIVE_DIR="${INST_DIR}/horizon-native-mods"
MODS_TXT="${INST_DIR}/horizon-mods.txt"
RELEASE_URL="https://github.com/Ghost-cpu-lab/elitex-horizon/releases/download/v0.3.2/elitex-0.3.2.hmod"
HMOD_FILE=""

for candidate in \
  "$ROOT/dist/elitex-0.3.2.hmod" \
  "$ROOT/elitex-0.3.2.hmod" \
  "${HOME}/Downloads/elitex-0.3.2.hmod"
do
  if [ -f "$candidate" ]; then
    HMOD_FILE="$candidate"
    break
  fi
done

mkdir -p "$NATIVE_DIR"

if [ -z "$HMOD_FILE" ]; then
  echo "[DOWNLOAD] Baixando elitex-0.3.2.hmod da Release v0.3.2..."
  mkdir -p "$ROOT/dist"
  HMOD_FILE="$ROOT/dist/elitex-0.3.2.hmod"
  if ! curl -fL --progress-bar "$RELEASE_URL" -o "$HMOD_FILE"; then
    rm -f "$HMOD_FILE"
    echo "[ERRO] Falha ao baixar elitex-0.3.2.hmod."
    echo "Você também pode instalar direto pelo Horizon Launcher: Mods -> Add from GitHub -> https://github.com/Ghost-cpu-lab/elitex-horizon"
    exit 1
  fi
fi

# Remove pacote antigo dividido para evitar conflito de ID
rm -f "${INST_DIR}/horizon-mods/elitex.hmod" "${NATIVE_DIR}/elitex_core.hmod"

cp "$HMOD_FILE" "${NATIVE_DIR}/elitex.hmod"
echo "[OK] Instalado ${NATIVE_DIR}/elitex.hmod"

touch "$MODS_TXT"
if grep -q "^mod\.elitex:" "$MODS_TXT"; then
  sed -i "s/^mod\.elitex:.*/mod.elitex:true/" "$MODS_TXT"
else
  echo "mod.elitex:true" >> "$MODS_TXT"
fi

BUILD_ARGS=(native-build --instance "$INSTANCE" --trust-native-code)
if [ -n "$HORIZON_VERSION" ]; then
  BUILD_ARGS+=(--version "$HORIZON_VERSION")
fi

echo "[BUILD] Compilando e instalando elitex na instância '${INSTANCE}'..."
if ! horizon-launcher "${BUILD_ARGS[@]}"; then
  echo ""
  echo "[DICA] Se o erro mencionar 'mod tools ... aren't ready yet' (versão -mirror), rode especificando a versão oficial:"
  echo "  $0 ${INSTANCE} nightly-2026-12-06-11cd443"
  exit 1
fi

echo "[OK] Elite X Quality Guns v0.3.2 instalado e pronto na instância '${INSTANCE}'!"
