# Elite X Quality Guns — Horizon (Rust 26.3)

Port completo em Rust do **Elite X Quality Guns** para o **[Horizon](https://playhorizon.dev)** (Minecraft 26.3 em Rust).

📦 **Downloads prontos:** acesse a aba **[Releases](https://github.com/Ghost-cpu-lab/elitex-horizon/releases/latest)**

## O que está incluído
- **47 armas 3D** com modelos Bedrock `.geo.json`, texturas UV, braços do jogador alinhados e peças `*_illuminated` que brilham no escuro
- **Balística real** (velocidade, gravidade, atrito, queda de dano por distância, perfuração, headshot e divisão de dano normal / armor-piercing)
- **Animações Bedrock completas** (`draw`, `shoot`, `shoot_last`, `shoot_left`/`right`, `reload_tactical`, `reload_empty`, recarga cartucho a cartucho com loop, `bolt`, `inspect`, `walk_*`, `run_*`, seletor de modo de tiro, câmera e estabilização ADS)
- **VFX completos:** muzzle flash 2 camadas em brilho máximo, ejeção 3D de cápsulas girando, fumaça no cano, traçantes 3D, raios zigue-zague (Wunderwaffe / Cajado Elétrico), anéis de plasma (Ray Gun), laser carmesim (Ray Gun Mk2), partículas elementais e explosões
- **Bancada de Armas 3D funcional (`elitex:elitebench`):** clique direito abre a GUI tática com 9 abas, 83 receitas (47 armas, 20 munições e 16 acessórios), stats da arma, contagem ao vivo do inventário e fabricação validada no servidor
- **571 sons `.ogg`** sincronizados com eventos de tiro, recarga e keyframes de animação

## Controles
- **Clique esquerdo:** Atirar
- **Clique direito:** Mirar (ADS com zoom)
- **`R`:** Recarregar
- **`G`:** Trocar modo de tiro (`SEMI` / `AUTO` / `RAJADA`)
- **`H`:** Inspecionar arma
- **Clique direito na Bancada de Armas:** Abrir menu de fabricação

## Como instalar

> **Importante:** este port é composto por **dois arquivos** — o motor nativo em Rust (`elitex_core-0.1.0.hmod`) e o pacote de assets (`elitex-6.1.0.hmod`). **Apenas copiar os arquivos para a pasta não é suficiente**: mods nativos do Horizon precisam ser compilados pelo `horizon-launcher native-build` para a instância.

### Opção 1 — Instalação automática (Recomendada)
Clone o repositório e rode o script de instalação informando o ID da sua instância no Horizon:

```bash
git clone https://github.com/Ghost-cpu-lab/elitex-horizon.git
cd elitex-horizon
chmod +x install.sh
./install.sh MINHA_INSTANCIA
```

O script baixa automaticamente o `elitex-6.1.0.hmod` da [Release v0.1.0](https://github.com/Ghost-cpu-lab/elitex-horizon/releases/tag/v0.1.0) (caso não esteja em `dist/` ou `~/Downloads`), instala na instância e compila o mod nativo `elitex_core`.

Se a sua instância estiver em uma versão `-mirror` sem mod tools publicadas, passe a versão oficial do Horizon como segundo argumento:
```bash
./install.sh MINHA_INSTANCIA nightly-2026-12-06-11cd443
```

### Opção 2 — Instalação manual pelos arquivos da Release
1. Baixe **ambos** os arquivos na [Release mais recente](https://github.com/Ghost-cpu-lab/elitex-horizon/releases/latest):
   - `elitex-6.1.0.hmod` (assets: modelos 3D, texturas, animações, sons e itens)
   - `elitex_core-0.1.0.hmod` (mod nativo em Rust: engine, render 3D, animações, VFX e bancada)
2. Copie cada arquivo para a pasta certa da sua instância (`~/.local/share/horizon/instances/MINHA_INSTANCIA`):
   - `elitex-6.1.0.hmod` → `horizon-mods/elitex.hmod`
   - `elitex_core-0.1.0.hmod` → `horizon-native-mods/elitex_core.hmod`
3. Garanta que ambos estejam habilitados em `horizon-mods.txt`:
   ```text
   mod.elitex:true
   mod.elitex_core:true
   ```
4. Compile o mod nativo na instância:
   ```bash
   horizon-launcher native-build --instance MINHA_INSTANCIA --trust-native-code
   ```
   *(Se o launcher reclamar de versão `-mirror`, adicione `--version nightly-2026-12-06-11cd443`.)*

## Créditos e Licença
- **Código Rust (engine, renderizador 3D, animações, VFX, bancada e ferramentas):** MIT — por **Wess2**.
- **Mod original e assets (*Elite X Quality Guns*):** **Argos Williams / ElitexUltraStudios** ([CurseForge](https://www.curseforge.com/minecraft/mc-mods/elite-x-quality-guns)), licença *All Rights Reserved, Creative Commons Attribution*.
  > **Aviso:** conforme a [política do Horizon Mods](https://github.com/horizon-rust/horizon-mods/blob/main/MOD-POLICY.md), para publicar `elitex-6.1.0.hmod` na loja oficial do Horizon é necessário anexar autorização por escrito do autor original. O código nativo (`elitex_core`) é 100% autoral em Rust sob licença MIT.
