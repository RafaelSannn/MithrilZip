<p align="center"><img src="docs/media/mithrilzip.png" width="76" height="76" alt="Ícone do MithrilZip"></p>

# MithrilZip

Gerenciador de arquivos compactados escrito em Rust. Abra um arquivo, selecione o que precisa e cole no Explorer com `Ctrl+V`. O nome vem do mithril, o metal leve e resistente de *O Senhor dos Anéis*.

[Página do projeto](docs/index.html) · [English](docs/en.md) · [Español](docs/es.md) · [Arquitetura e contribuição](docs/dev.md)

## Baixar para Windows x64

[Instalador do Windows](https://github.com/RafaelSannn/MithrilZip/releases/latest/download/MithrilZip-Setup-win-x64.exe) · [ZIP portátil](https://github.com/RafaelSannn/MithrilZip/releases/latest/download/MithrilZip-Portable-win-x64.zip) · [SHA-256 dos downloads](https://github.com/RafaelSannn/MithrilZip/releases/latest/download/SHA256SUMS.txt)

O instalador configura o aplicativo para o usuário atual, oferece um atalho no menu Iniciar e registra a desinstalação. Para instalar de forma silenciosa, execute `MithrilZip-Setup-win-x64.exe /VERYSILENT /SUPPRESSMSGBOXES /NORESTART`.

A versão instalada consulta a última release estável do repositório oficial ao abrir. Quando houver uma versão mais nova, o aplicativo baixa o instalador em segundo plano, confere o SHA-256 publicado pela API do GitHub e aplica a atualização ao fechar, com as operações de arquivo concluídas. O menu **Atualizações** permite conferir agora ou desativar o comportamento. No ZIP portátil, a instalação de uma nova versão é manual. [API de releases do GitHub](https://docs.github.com/en/rest/releases/releases#get-the-latest-release)

## Primeiros passos

Para usar o ZIP portátil, extraia `MithrilZip-Portable-win-x64.zip` e abra `MithrilZip.exe`. Mantenha a pasta `engine` junto do executável. As duas opções incluem o 7-Zip e dispensam a instalação do .NET, do Rust ou do Git.

| Função | Onde encontrar |
| --- | --- |
| Abrir um arquivo compactado | **Abrir arquivo** no topo, `Ctrl+O` ou arraste um pacote para a janela. |
| Navegar | Clique duas vezes em uma pasta. Use a seta ou `Alt+↑` para subir. Filtre na caixa acima da lista. |
| Colar no Explorer | Selecione um arquivo ou pasta na lista. Use **Copiar** ou `Ctrl+C`. Quando a barra inferior confirmar a cópia, pressione `Ctrl+V` na pasta de destino. |
| Extrair | Use **Extrair tudo** ou **Extrair seleção** (`Ctrl+E`) na barra de ações. **Abrir pasta** aparece depois da extração. |
| Compactar | **Criar arquivo** ou `Ctrl+N`. Escolha arquivos e pastas, formato, nível de compressão e destino. |
| Adicionar e excluir | **Adicionar à raiz** e **Excluir** na barra de ações. Disponível para ZIP, 7z e TAR comuns. |
| Testar integridade | **Testar integridade** na barra de ações ou no menu do Explorer. |
| Abrir um item | Clique duas vezes no item ou use **Abrir item** no menu da lista. |
| Idioma | Seletor no topo com português do Brasil, inglês e espanhol. |

O `Ctrl+C` prepara em uma pasta temporária apenas os itens selecionados. Ao colar um arquivo que estava dentro de uma subpasta, ele vai diretamente para o destino. Ao colar uma pasta, a estrutura interna é preservada. O cache antigo é limpo quando o aplicativo é aberto novamente, respeitando os arquivos ainda apontados pela área de transferência.

## Menu do Explorer

O instalador inclui a opção de adicionar o submenu. No ZIP portátil, configure-o pelo PowerShell com o comando abaixo. A integração é por usuário e dispensa administrador.

```powershell
.\Menu-Explorer.ps1 -Action Install -Language pt-BR
```

Clique com o botão direito em um arquivo compactado e abra **MithrilZip**. No Windows 11, o submenu fica em **Mostrar mais opções** ou `Shift+F10`.

- **Abrir arquivo**, **Testar integridade** e **SHA-256** trabalham sobre o pacote selecionado.
- **Extrair para…** abre o seletor de pasta. **Extrair aqui** extrai no local do pacote. **Extrair para uma pasta** usa o nome do pacote.
- **Extrair aqui (inteligente)** mantém o item na pasta atual quando o pacote tem um único item na raiz. Com vários itens, cria uma pasta com o nome do pacote.
- **Compactar com MithrilZip…** aparece ao clicar com o botão direito em um arquivo ou pasta comum.

Para remover o menu, rode `.\Menu-Explorer.ps1 -Action Remove`. Para trocar o idioma do menu, repita a instalação com `-Language en` ou `-Language es`. A integração usa os comandos estáticos por usuário do Windows. [Documentação da Microsoft](https://learn.microsoft.com/en-us/windows/win32/shell/creating-static-cascading-menus)

## Formatos e senhas

- **Criar** — ZIP, 7z, TAR, TAR.GZ, TAR.BZ2, TAR.XZ e WIM.
- **Abrir, testar e extrair** — ZIP/ZIPX, 7z, RAR/RAR5, TAR e variantes compactadas, GZIP, BZIP2, XZ, Zstandard, CAB, ISO, WIM e outros formatos reconhecidos pelo 7-Zip. Para arquivos em vários volumes, selecione o primeiro e mantenha todos na mesma pasta. [Formatos do 7-Zip](https://www.7-zip.org/)
- **Senhas** — a janela de criação permite criptografar ZIP e 7z. Com 7z também é possível esconder os nomes dos arquivos. A criação de ZIP com senha usa caracteres ASCII imprimíveis.
- A extração do app pede outro destino em caso de conflito. O Explorer cuida de conflitos durante a colagem. Links e outros itens especiais são recusados na extração. O motor propaga a marca de origem da internet no Windows.

## Linux

A interface e o núcleo Rust foram preparados para Linux com a CLI `7zz`. O repositório inclui um [menu de serviço do Dolphin](integration/linux/mithrilzip-dolphin.desktop) com as ações de arquivo compactado. O pacote portátil e a integração de cópia de arquivos foram desenvolvidos e testados para Windows. Veja os passos de compilação e integração em [docs/dev.md](docs/dev.md).

## Créditos

O 7-Zip 26.06 de Igor Pavlov fornece os codecs. O pacote inclui seus arquivos de licença e o código-fonte oficial correspondente. A organização do menu, a extração inteligente, a ação de abrir o destino e o SHA-256 têm como referência o repositório do NanaZip. O código Rust e a identidade visual são do MithrilZip. [7-Zip 26.06](https://github.com/ip7z/7zip/releases/tag/26.06) · [M2Team/NanaZip](https://github.com/M2Team/NanaZip#features)
