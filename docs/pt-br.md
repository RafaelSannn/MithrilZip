<p align="center"><img src="media/mithrilzip.png" width="76" height="76" alt="Ícone do MithrilZip"></p>

# MithrilZip

Gerenciador de arquivos compactados em Rust para Windows e Linux com **Motor Híbrido paralelo**, integração real com Explorer e KDE Dolphin e **zero telemetria**.

[Site do projeto](https://rafaelsannn.github.io/MithrilZip/pt-br.html) · [English README](../README.md) · [Español](es.md) · [Benchmarks](benchmarks.md) · [Galeria de temas](../README.md#themes) · [Desenvolvimento](dev.md)

## Download

- **Windows x64:** instale via **WinGet** (`winget install RafaelSannn.MithrilZip`) ou baixe [MithrilZip-Setup-win-x64.exe](https://github.com/RafaelSannn/MithrilZip/releases/latest/download/MithrilZip-Setup-win-x64.exe) (instalação por usuário sem administrador, 7-Zip embutido, menu do Explorer e auto-update com SHA-256).
- **Linux x64:** baixe o **AppImage universal** (`zstd`, auto-update atômico) ou o **tarball portátil** com `./install.sh` (sem `sudo`, com ícones MIME e menus do KDE Dolphin) em [GitHub Releases](https://github.com/RafaelSannn/MithrilZip/releases) e valide contra `SHA256SUMS.txt`.

## Novidades da 0.11.3

- **Motor Híbrido expandido em Rust puro (`#[forbid(unsafe_code)]`):**
  - **ZIP Nível 2:** roteamento por magic bytes (inclusive `.apk`, `.jar`, `.epub`, `.docx` e ZIPs renomeados), Zstd-in-ZIP e edição direta sem recompressão — alcançando **9,20×** na listagem de 10.000 arquivos `.zip` (7,9 ms), **17,99×** na extração de 256 MiB `.zip` (29,0 ms) e **112,44×** no Quick Preview sem subprocesso (1,3 ms para 50 leituras) comparado ao `7zz`.
  - **Fluxos `.tar.*` em passada única + `lz4`/`brotli`:** extração em passada única (`166,9 ms` em 256 MiB `.tar.zst`, **1,53×** vs `7zz` e **2,06×** vs `ark -b`), com suporte nativo a `.gz`, `.bz2`, `.xz`, `.zst`, `.lz4` e `.br` (com `BombGuardReader` e delegação automática de `.xz`/`.bz2` > 8 MiB para `7zz`).
  - **`.7z` nativo com corte por benchmark:** listagem (**3,77×**), preview não-sólido (**3,43×**) e extração não-sólida (**6,54×**) em Rust puro; `.7z` sólido, preview profundo (> 4 MiB), blocos > 8 MiB, criptografia e BCJ2 usam `7zz` automaticamente.
  - **Contêineres por `seek` (`.iso`/`.udf`, `.deb`, `.cab`):** leitura, listagem, Quick Preview parcial sem extrair o contêiner inteiro e extração nativa para ISO 9660/UDF (`hadris-iso`/`hadris-udf`), `.deb` (`ar` + motor `.tar.*`) e `.cab` (Store/MSZIP/LZX, com `BombGuard` por arquivo, restauração de `mtime` e fallback automático para `7zz` em Quantum/spanned/folders sólidos grandes). `.rar`/`.rar5`, `.wim`/`.esd` e `.dmg` seguem permanentemente no `7zz`. Veja os [benchmarks completos](benchmarks.md).
- **Manipulação direta dentro do pacote (estilo Ark):** clique com o botão direito dentro de um arquivo aberto para **Espiar** (`Space` / `Ctrl+P`), **Abrir em aplicativo externo / Abrir com…**, **Renomear…** (`F2`), **Remover** (`Del`), **Recortar / Copiar / Colar** (`Ctrl+X`/`Ctrl+C`/`Ctrl+V`, tanto internamente quanto com Explorer/Dolphin) e **Adicionar arquivos/pasta…** (`Alt+A`) na subpasta aberta. Ative colunas técnicas opcionais (**Taxa %**, **CRC**, **Método**, **Modo**) e veja a barra recolhível de **Comentário** quando o pacote possuir um. Formatos somente-leitura (`.rar`, `.iso`, `.deb`, `.cab`, volumes divididos) mantêm ações de escrita desabilitadas com dica explicativa.
- **Extract Smart orgânico:** analisa o conteúdo útil da raiz ignorando lixo de SO (`__MACOSX`, `.DS_Store`, `Thumbs.db`, `desktop.ini`): extrai direto para `1` item útil ou `2` arquivos soltos na raiz, e cria uma pasta limpa (removendo sufixos compostos como `.tar.gz`, `.tar.zst`, `.part1.rar`, `.7z.001`) para `3+` itens ou `2` itens contendo pasta.
- **Auto-Update interativo com SHA-256:** checagem leve na API do GitHub com banner clicável **Atualizar agora**, modal com progresso real `0% → 100%` e botão **Cancelar**, verificação obrigatória contra `SHA256SUMS.txt` antes de tocar no disco, teto de descompressão (`384 MiB`) no tarball Linux, bloqueio se houver operação ativa, aplicação atômica e reinício automático no **AppImage** (`$APPIMAGE`), em **`~/.local/`** (sem erro `ETXTBSY`) e no **Windows** (`/RELAUNCH`). Instalações somente-leitura (ex.: `/usr/bin`) são detectadas antes do download.
- **Progresso real em porcentagem:** todas as operações (listagem, extração, compactação, verificação e lote) mostram porcentagem real em tempo real em vez de estado indeterminado.

## Atalhos principais

| Atalho | Ação |
| --- | --- |
| `Ctrl+O` / `Ctrl+N` | Abrir arquivo / Criar arquivo compactado. |
| `Ctrl+F` | Filtrar recursivamente dentro do arquivo aberto. |
| `Space` / `Ctrl+P` | Abrir/fechar **Quick Preview** (texto, código, logs, `.png`/`.jpg`/`.bmp`/`.ico` e metadados sem criar temporários). |
| `Ctrl+X` / `Ctrl+C` / `Ctrl+V` | Recortar, copiar (interno + Explorer/Dolphin via Wayland/X11) e colar itens dentro do pacote ou do gerenciador de arquivos. |
| `Ctrl+E` | Extrair seleção para pasta escolhida. |
| `F2` / `Del` / `Alt+A` | Renomear item, remover do pacote ou adicionar arquivos na subpasta atual. |
| `Alt+↑` / `Esc` | Subir para pasta pai / Fechar preview ou cancelar tarefa. |

## Integração com Windows Explorer e KDE Dolphin

- Menus de contexto ordenados colocando as ações principais primeiro (**Extrair aqui (inteligente)**, **Extrair aqui**, **Extrair para pasta**, **Extrair para…**, **Abrir arquivo**, **Extrair em lote…**), seguidas de **Testar integridade** + **SHA-256** e ações de compactação, cada uma com ícone dedicado.
- Extrações diretas e compactações rápidas (`.zip` / `.7z`) executam silenciosamente numa janela compacta flutuante com progresso e ETA sem abrir a janela principal.
- **Configurações → Formatos padrão:** associações por usuário sem administrador/root (`HKCU` no Windows; `xdg-mime` + menus do KDE Dolphin no Linux) com ícones customizados por formato.
- **Configurações → Tema:** 11 temas embutidos (incluindo *Liquid Glass*, *Dracula*, *Nord Frost*, *Catppuccin Mocha*, *Solarized Dark* e 3 temas *Conforto Protanopia*) + modo *Do sistema* via Windows DWM e Linux XDG Desktop Portal. Veja a [galeria de temas](../README.md#themes).

## Linux (x64)

```bash
# AppImage universal (zstd + auto-update atômico)
chmod +x MithrilZip-*-linux-x64.AppImage
./MithrilZip-*-linux-x64.AppImage

# Tarball portátil + instalação por usuário (sem sudo)
tar -xzf MithrilZip-*-linux-x64.tar.gz
cd MithrilZip-*-linux-x64
./install.sh        # flags: --dolphin | --no-mime-icons · remova com ./uninstall.sh
```

Detalhes de compilação, empacotamento e variáveis de build em [docs/dev.md](dev.md#linux-and-dolphin).

## Segurança, Licenças e Apoio

- **Licença (`GPL-3.0-only` a partir da `v0.10.0`; até `v0.9.1` sob MIT):** [LICENSE](../LICENSE) · **Marca e ativos visuais:** [TRADEMARKS.md](../TRADEMARKS.md) · **Licenças de terceiros (incluindo 7-Zip LGPL/unRAR e crates Rust):** [THIRD_PARTY_LICENSES.md](../THIRD_PARTY_LICENSES.md)
- **Política de segurança e zero telemetria:** [SECURITY.md](../SECURITY.md) · **Como contribuir:** [CONTRIBUTING.md](../CONTRIBUTING.md)
- **Apoio independente:** se o MithrilZip ajuda no seu dia a dia, você pode apoiar o projeto no [Ko-fi](https://ko-fi.com/rafaelsannn).
