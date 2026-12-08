#!/usr/bin/env bash
# Instala o pacote de assets (elitex) e compila/instala o mod nativo (elitex_core)
# em uma instância do Horizon Launcher.
# Uso: ./install.sh <nome-da-instancia>
set -euo pipefail

INSTANCE="${1:-}"
if [ -z "$INSTANCE" ]; then
  echo "Uso: $0 <nome-da-instancia-horizon>"
  echo "Exemplo: $0 elite-x-dev"
  exit 1
fi

ROOT="$(cd "$(dirname "$0")" && pwd)"
INST_DIR="${HOME}/.local/share/horizon/instances/${INSTANCE}"
MODS_DIR="${INST_DIR}/horizon-mods"

if [ ! -d "$INST_DIR" ]; then
  echo "Erro: instância '${INSTANCE}' não encontrada em ${INST_DIR}"
  exit 1
fi

mkdir -p "$MODS_DIR"
if [ -f "$ROOT/dist/elitex-6.1.0.hmod" ]; then
  cp "$ROOT/dist/elitex-6.1.0.hmod" "$MODS_DIR/elitex.hmod"
  echo "[OK] Instalado $MODS_DIR/elitex.hmod"
else
  echo "[AVISO] dist/elitex-6.1.0.hmod não encontrado (gere-o com tools/build_port.py)."
fi

echo "[BUILD] Compilando e instalando elitex_core na instância '${INSTANCE}'..."
exec horizon-launcher native-build "$ROOT/native" --instance "$INSTANCE" --trust-native-code
