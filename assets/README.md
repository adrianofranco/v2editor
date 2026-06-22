# assets/

Arte do jogo Victoria 2 usada pela **GUI nativa** (`vic2-editor`) como background e
bandeiras, carregada em runtime. São opcionais: sem elas a GUI funciona igual.

## Conteúdo

| Caminho                     | Origem (instalação Vic2)        | Uso                                  | Formato        |
| --------------------------- | ------------------------------- | ------------------------------------ | -------------- |
| `backgrounds/load_bg.jpg`   | `load_bg.jpg` (700×400)         | background da janela/tela inicial    | JPEG (pronto)  |
| `icon/Victoria2.ico`        | `Victoria2.ico`                 | ícone do app                         | ICO (pronto)   |
| `flags/*.tga` (1362)        | `gfx/flags/*.tga`               | bandeira por TAG/governo nas views   | TGA RGBA       |

Backgrounds extras **não** copiados (precisam conversão de DXT/DDS → PNG antes do
egui/web): `gfx/loadingscreens/load_1..7.dds` (1024×1024) e `gfx/load_textbg.dds`.

## Como (re)importar

Os binários acima são **gerados a partir da sua instalação** via script — não são
versionados (ver `.gitignore`). Para popular `assets/` localmente:

```bash
scripts/import-assets.sh "/caminho/para/SteamLibrary/steamapps/common/Victoria 2"
```

(O padrão do script aponta para a instalação detectada neste ambiente.)

## ⚠️ Licença / direitos autorais

Estes arquivos são **arte proprietária da Paradox Interactive**, copiados de uma
instalação legítima para uso **pessoal** com esta ferramenta. **Não redistribuir**
nem incluir em qualquer release público do editor. Por isso o conteúdo binário de
`assets/` está no `.gitignore`; apenas este README e o script de import são
versionados. O usuário final reimporta a partir da própria cópia do jogo.
