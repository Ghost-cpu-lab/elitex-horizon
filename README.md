# Elite X Quality Guns — Horizon (Rust 26.3)

Port completo em Rust do **Elite X Quality Guns** para o **[Horizon](https://playhorizon.dev)** (Minecraft 26.3 em Rust).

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

## Instalação rápida (local)
Os dois arquivos prontos ficam em `dist/`:
- `dist/elitex_core-0.1.0.hmod` — mod nativo em Rust (engine, render 3D, animações, VFX e bancada)
- `dist/elitex-6.1.0.hmod` — pacote de assets/conteúdo (modelos 3D, texturas, animações, sons e itens)

Para instalar em uma instância do Horizon (substitua `MINHA_INSTANCIA` pelo nome da sua instância):
```bash
./install.sh MINHA_INSTANCIA
```

## Como publicar no GitHub e enviar para o Horizon Store
1. Crie um repositório vazio no seu GitHub e envie esta pasta:
   ```bash
   git remote add origin https://github.com/SEU_USUARIO/elitex-horizon.git
   git branch -M main
   git push -u origin main
   ```
2. Crie uma **Release** (`v0.1.0`) no GitHub e anexe `dist/elitex_core-0.1.0.hmod` (e `dist/elitex-6.1.0.hmod` somente se tiver permissão por escrito do autor original — veja o aviso de licença abaixo).
3. Use os manifests prontos em [`store/elitex_core.toml`](store/elitex_core.toml) e [`store/elitex.toml`](store/elitex.toml) para abrir o Pull Request em [`horizon-rust/horizon-mods`](https://github.com/horizon-rust/horizon-mods).

## Créditos e Licença
- **Código Rust (engine, renderizador 3D, animações, VFX, bancada e ferramentas):** MIT — por **Wess2**.
- **Mod original e assets (*Elite X Quality Guns*):** **Argos Williams / ElitexUltraStudios** ([CurseForge](https://www.curseforge.com/minecraft/mc-mods/elite-x-quality-guns)), licença *All Rights Reserved, Creative Commons Attribution*.
  > **Importante:** conforme a [política do Horizon Mods](https://github.com/horizon-rust/horizon-mods/blob/main/MOD-POLICY.md), para distribuir publicamente `elitex-6.1.0.hmod` (os assets do `.jar` original) na loja oficial do Horizon é necessário anexar autorização por escrito do autor original. O código nativo (`elitex_core`) é 100% autoral em Rust sob licença MIT.
