# Arquitetura e contribuição

## Compilar no Windows

Instale o Rust estável e o linker para o alvo do seu computador. Em Windows x64, o alvo MSVC usa as ferramentas C++ do Visual Studio. O alvo GNU usa um linker compatível com MinGW. O programa publicado não precisa dessas ferramentas. [Instalação do Rust](https://rust-lang.org/tools/install/)

Na raiz do projeto, execute os comandos abaixo. O script baixa os ativos verificados do 7-Zip, sem instalar o 7-Zip no sistema.

```powershell
.\scripts\Preparar-7Zip.ps1
.\scripts\Preparar-InnoSetup.ps1
$env:MITHRILZIP_7ZIP = (Resolve-Path .\.tools\7zip\7z.exe).Path
cargo run --locked
cargo test --locked --no-default-features
.\scripts\Empacotar-Windows.ps1
```

A pasta `dist` recebe `MithrilZip-Setup-win-x64.exe` e `SHA256SUMS.txt`. Com um compilador diferente do padrão, use `-Cargo`, `-Target` ou `-SkipBuild`. Use `-Repository dono/repositorio` para compilar apontando a atualização para um repositório público específico. A hospedagem oficial é definida pelo GitHub Actions durante o build. Para instalação silenciosa em testes ou administração, use `/VERYSILENT /SUPPRESSMSGBOXES /NORESTART`.

## Componentes

| Caminho | Responsabilidade |
| --- | --- |
| `src/archive.rs` | Descoberta da CLI, leitura, estrutura de pastas, extração, compactação, teste, edição e SHA-256. |
| `src/desktop.rs` | Interface egui, diálogo de configuração, seleção, navegação, operação em segundo plano e cancelamento. |
| `src/platform.rs` | Área de transferência de arquivos do Windows, cache e abertura de itens pelo sistema. |
| `src/update.rs` | Consulta de releases estáveis, validação da URL e do SHA-256 e aplicação da atualização ao fechar. |
| `src/i18n.rs` | Idiomas e armazenamento da preferência selecionada. Os rótulos são declarados junto do controle correspondente. |
| `scripts/Menu-Explorer.ps1` | Instalação e remoção dos verbos estáticos na área do usuário. `-Action Plan` mostra as ações sem alterar o registro. |
| `integration/linux/mithrilzip-dolphin.desktop` | Menu de serviço do KDE Dolphin com os mesmos parâmetros de linha de comando. |
| `tests/archive.rs` | Casos de integração com a CLI real em arquivos sintéticos. |
| `integration/windows/MithrilZip.iss` | Instalador por usuário, atalho no menu Iniciar e desinstalação. |

Os processos do 7-Zip são iniciados diretamente com argumentos separados. A aplicação prepara a seleção em um diretório de trabalho, valida a saída e publica somente os caminhos esperados. As senhas são enviadas pelo stdin. Os formatos com dados de um único fluxo, como TAR.GZ, são descompactados para permitir a navegação no TAR interno.

## Linux e Dolphin

Instale uma CLI completa `7zz` e os pacotes de desenvolvimento da interface gráfica da sua distribuição. O eframe documenta as dependências de X11 e Wayland. Execute `cargo run --locked` para desenvolvimento ou `cargo build --release --locked` para gerar o executável. [Documentação do eframe](https://github.com/emilk/egui/tree/main/crates/eframe)

Com `mithrilzip` instalado em um diretório do `PATH`, coloque o menu do Dolphin na pasta de dados do KDE.

```sh
menu_dir="${XDG_DATA_HOME:-$HOME/.local/share}/kio/servicemenus"
install -d "$menu_dir"
install -m 755 integration/linux/mithrilzip-dolphin.desktop "$menu_dir/mithrilzip.desktop"
```

O Dolphin pode exigir que o arquivo `.desktop` esteja marcado como executável. As ações de colagem de arquivos no Linux dependem do gerenciador e do protocolo de área de transferência. [Guia oficial do Dolphin](https://develop.kde.org/docs/apps/dolphin/service-menus/)

## Idiomas

O seletor no topo altera a interface. `MITHRILZIP_LANG=pt-BR`, `en` ou `es` pode sobrescrever a preferência em uma execução. Para adicionar um idioma, amplie a lista e os textos em `src/i18n.rs` e `src/desktop.rs`, incluindo os rótulos de Explorer e Dolphin. O sistema escolhe a língua dos seletores nativos. Detalhes vindos da CLI podem aparecer em inglês.

## Publicar no GitHub

O `README.md` é a página principal do código. A página do produto está em `docs/index.html`. Para servi-la com GitHub Pages, selecione a branch de publicação e a pasta `/docs` nas configurações. [Origem de publicação no GitHub Pages](https://docs.github.com/en/pages/getting-started-with-github-pages/configuring-a-publishing-source-for-your-github-pages-site)

Para lançar uma nova versão, incremente a versão do `Cargo.toml`, atualize o `Cargo.lock`, faça o commit e envie a tag no formato `vX.Y.Z`. O workflow `.github/workflows/release.yml` confere a correspondência da tag, testa em Windows, gera o instalador e o checksum e publica uma release estável. Apenas o job de publicação tem permissão de escrita. [Comando `gh release create`](https://cli.github.com/manual/gh_release_create)

Antes de publicar, a máquina virtual Windows do GitHub Actions executa o `cargo-audit` com a base RustSec atualizada. Também instala o Setup em uma pasta de teste, verifica o ícone nativo do executável e as ações de compactação no Explorer e inicia o 7-Zip incluído no pacote.

Para executar a publicação de uma tag existente, abra o workflow **Release Windows** na aba **Actions** e acione **Run workflow**, informando `release_tag`.

A atualização usa HTTPS e confia na release do repositório incorporado ao binário. O SHA-256 verifica a integridade do arquivo via metadados da mesma origem. A compilação atual gera um instalador sem assinatura Authenticode. O instalador espera o processo sair e, se outra instância continuar aberta, o Windows mantém a instalação anterior em uso para a próxima tentativa.

## Versionamento

O MithrilZip usa `MAIOR.MENOR.CORREÇÃO` e adota a seguinte convenção durante a série `0.x`. [Versionamento semântico](https://semver.org/)

| Exemplo | Quando usar |
| --- | --- |
| `0.3.3` e `0.3.4` | Correções de estabilidade, segurança, interface, traduções e instalação dentro da mesma série. |
| `0.4.0` | Nova função principal, como compactar uma seleção múltipla em um único arquivo ou extrair vários pacotes em lote. |
| `1.0.0` | Primeiro marco de compatibilidade estável para o instalador, a atualização e os comandos documentados. |

Uma futura versão de testes pode usar `0.4.0-beta.1`. O atualizador integrado acompanha as releases estáveis. Cada instalador publicado fica associado à sua própria tag.
