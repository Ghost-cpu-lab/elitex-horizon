# Elite X Quality Guns — Horizon (Rust 26.3)

🌐 [English](README.md) | **Português (BR)**

Port completo em Rust do **Elite X Quality Guns** para o **[Horizon](https://playhorizon.dev)** (Minecraft 26.3 em Rust) — em **um único arquivo `.hmod` (~30 MiB)** com o motor Rust + todos os assets juntos!

📦 **Download direto:** **[Última Release (v0.3.2)](https://github.com/Ghost-cpu-lab/elitex-horizon/releases/latest)**

## Instalação fácil pelo Horizon Launcher (sem terminal / sem código)

### Opção 1 — Pela loja oficial do Horizon (quando aprovado no registro)
1. Abra o **Horizon Launcher** e selecione sua instância.
2. Vá em **Mods → Horizon** e pesquise **Elite X Quality Guns**.
3. Clique em **Install** → **Build** → **Play**!

### Opção 2 — Direto do GitHub (funciona agora mesmo!)
1. Abra o **Horizon Launcher** e selecione sua instância.
2. Vá na aba **Mods** e clique em **Add from GitHub** (*Adicionar do GitHub*).
3. Cole este link:
   ```text
   https://github.com/Ghost-cpu-lab/elitex-horizon
   ```
4. Aceite o aviso de mod nativo, clique em **Install** → **Build** → **Play**!

> **Dica:** se o launcher avisar que *"mod tools aren't ready yet"* porque a instância está em uma versão `-mirror`, troque a versão da instância para **`nightly-2026-12-06-11cd443`** e clique em **Build** novamente.

## O que está incluído
- **47 armas 3D** com modelos Bedrock `.geo.json`, ícones transparentes limpos no inventário, texturas UV, braços do jogador alinhados em 1ª pessoa, renderização 3D completa em 3ª pessoa e peças `*_illuminated` que brilham no escuro
- **Balística real** (velocidade, gravidade, atrito, queda de dano por distância, perfuração, headshot, divisão de dano normal / armor-piercing e registro completo de disparos em full-auto sem perda por invulnerabilidade)
- **Animações Bedrock completas** (`draw`, `shoot`, `shoot_last`, `shoot_left`/`right`, `reload_tactical`, `reload_empty`, recarga cartucho a cartucho com loop, `bolt`, `inspect`, `walk_*`, `run_*`, seletor de modo de tiro, câmera e transição ADS suave em qualquer FPS)
- **VFX completos:** muzzle flash 2 camadas em brilho máximo, ejeção 3D de cápsulas girando, fumaça no cano, traçantes 3D, raios em cadeia (Wunderwaffe / Cajado Elétrico), anéis de plasma (Ray Gun), laser carmesim (Ray Gun Mk2), partículas elementais e explosões em área
- **Bancada de Armas 3D funcional (`elitex:elitebench`):** faça a bancada na mesa de trabalho comum (desbloqueada no Livro de Receitas) e clique direito em qualquer um dos 2 blocos dela para abrir a GUI tática com 9 abas, 83 receitas (47 armas, 20 munições e 16 acessórios), stats da arma, botão clicável da munição de cada arma, contagem ao vivo do inventário e fabricação validada no servidor
- **571 sons `.ogg`** sincronizados com eventos de tiro, recarga, clique seco, hitmarker e keyframes de animação

## Controles
- **Clique esquerdo:** Atirar
- **Clique direito:** Mirar (ADS com zoom)
- **`R`:** Recarregar
- **`G`:** Trocar modo de tiro (`SEMI` / `AUTO` / `RAJADA`)
- **`H`:** Inspecionar arma
- **Clique direito na Bancada de Armas:** Abrir menu de fabricação

## Instalação alternativa via CLI (opcional)
Se preferir instalar pelo terminal em uma instância específica:
```bash
horizon-launcher mods add-github https://github.com/Ghost-cpu-lab/elitex-horizon --instance MINHA_INSTANCIA --trust-native-code
horizon-launcher native-build --instance MINHA_INSTANCIA --version nightly-2026-12-06-11cd443 --trust-native-code
```

Ou usando o script local:
```bash
./install.sh MINHA_INSTANCIA
```

## Créditos e Licença
- **Código Rust (engine, renderizador 3D, animações, VFX, bancada e ferramentas):** MIT — por **Wess2**.
- **Mod original e assets (*Elite X Quality Guns*):** **Argos Williams / ElitexUltraStudios** ([CurseForge](https://www.curseforge.com/minecraft/mc-mods/elite-x-quality-guns)), licença *All Rights Reserved, Creative Commons Attribution*.
  > **Aviso:** conforme a [política do Horizon Mods](https://github.com/horizon-rust/horizon-mods/blob/main/MOD-POLICY.md), para distribuir assets do mod original na loja oficial do Horizon é necessário anexar autorização por escrito do autor original. O código nativo em Rust é 100% autoral sob licença MIT.
