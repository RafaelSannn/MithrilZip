<p align="center"><img src="media/mithrilzip.png" width="76" height="76" alt="Ícone do MithrilZip"></p>

# MithrilZip

Gerenciador de arquivos compactados escrito em Rust. Abra um arquivo, selecione o que precisa e cole no Explorer com `Ctrl+V`.

[Página do projeto](https://rafaelsannn.github.io/MithrilZip/pt-br.html) · [English](../README.md) · [Español](es.md) · [Arquitetura e contribuição](dev.md)

## Baixar para Windows x64

[Baixar MithrilZip para Windows x64](https://github.com/RafaelSannn/MithrilZip/releases/latest/download/MithrilZip-Setup-win-x64.exe)

Abra o arquivo baixado, siga as telas do instalador e clique em **Concluir**. O instalador inclui o 7-Zip, adiciona o MithrilZip ao menu Iniciar e oferece um atalho na área de trabalho. Para remover o programa, use **Configurações → Aplicativos → Aplicativos instalados**.

A versão instalada consulta a última release estável do GitHub ao abrir. Após baixar e verificar o SHA-256, o MithrilZip aguarda as operações de arquivo terminarem e qualquer seleção copiada sair da área de transferência. Com 15 segundos de inatividade, o app fecha e instala a atualização. No menu **Atualizações**, você pode **Verificar agora** ou desmarcar **Fechar e atualizar automaticamente**. [API de releases do GitHub](https://docs.github.com/en/rest/releases/releases#get-the-latest-release)

## Primeiros passos

Abra o **MithrilZip** no menu Iniciar ou escolha-o em **Abrir com** para os formatos disponíveis.

![MithrilZip em português com um item selecionado em um 7z de demonstração](media/app-pt-br.jpg)

Para ver o ícone RAR nos arquivos `.rar`, escolha o MithrilZip como aplicativo padrão para esse formato. O aplicativo padrão pode ser alterado em **Abrir com → Escolher outro aplicativo** ou nas **Configurações** do Windows.

A partir da versão 0.3.4, o seletor de idioma oferece a opção **Do sistema** e o Explorer pode exibir miniaturas por formato. Para arquivos associados a uma versão anterior do MithrilZip, selecione o aplicativo novamente nas configurações do Windows se o ícone genérico ainda aparecer.

Na 0.4.0, arraste vários arquivos compactados ou clique em **Extrair em lote**. Escolha a pasta de destino uma vez. Cada pacote recebe uma pasta própria e o resumo mostra erros e tempos de extração. No Explorer, as opções de lote, ZIP e 7z aparecem em **Enviar para** quando a integração está ativa.

| Função | Onde encontrar |
| --- | --- |
| Abrir um arquivo compactado | **Abrir arquivo** no topo, `Ctrl+O` ou arraste um pacote para a janela. |
| Navegar | Clique duas vezes em uma pasta. Use a seta ou `Alt+↑` para subir. Filtre na caixa acima da lista. |
| Colar no Explorer | Selecione um arquivo ou pasta na lista. Use **Copiar** ou `Ctrl+C`. Mantenha o MithrilZip aberto e pressione `Ctrl+V` na pasta de destino. |
| Extrair | Use **Extrair tudo** ou **Extrair seleção** (`Ctrl+E`) na barra de ações. **Abrir pasta** aparece depois da extração. |
| Compactar | **Criar arquivo** ou `Ctrl+N`. Escolha arquivos e pastas, formato, nível de compressão e destino. |
| Adicionar e excluir | **Adicionar à raiz** e **Excluir** na barra de ações. Disponível para ZIP, 7z e TAR comuns. |
| Testar integridade | **Testar integridade** na barra de ações ou no menu do Explorer. |
| Abrir um item | Clique duas vezes no item ou use **Abrir item** no menu da lista. |
| Idioma | Seletor no topo com português do Brasil, inglês e espanhol. |
| Créditos | **Sobre** no topo mostra a versão e os links dos projetos de referência. |

O `Ctrl+C` registra a seleção. A extração começa quando o Explorador solicita os dados ao colar. Durante extrações mais demoradas, uma janela mostra o percentual e oferece o botão **Cancelar**. Um arquivo selecionado dentro de uma subpasta vai para o destino e uma pasta selecionada preserva sua estrutura.

Em **Configurações → Tema**, escolha Do sistema, Claro, Escuro, Dracula, Nord Frost, Catppuccin Mocha, Solarized Dark, Cyberpunk (Conforto Protanopia), Arcane (Conforto Protanopia), Paul Tol – Muted (Conforto Protanopia), Liquid Glass ou Liquid Glass Dark. Os temas Conforto Protanopia combinam paletas acessíveis de alto contraste com texto e ícones para distinguir estados. Liquid Glass traz vidro fosco claro em cristal esmeralda/menta, enquanto o Liquid Glass Dark oferece a contraparte escura em tom esmeralda. Ambos usam Acrylic em sistemas Windows compatíveis e um gradiente opaco quando o desfoque está indisponível ou o alto contraste do Windows está ativo.

**Configurações → Formatos padrão** permite escolher quaisquer extensões compatíveis (`.zip`, `.rar`, `.7z`, `.tar`, `.gz`, `.xz`, `.zst`, `.iso`, `.cab`, `.wim` e mais) com atalhos (**Mais usados**, **Selecionar todos**, **Desmarcar todos**), registrá-las por usuário no `HKCU` sem administrador, consultar o status real no Windows (**Padrão** / **Registrado**) e abrir diretamente os **Aplicativos padrão** do Windows quando for preciso confirmar o `UserChoice`.

Em **Configurações → Desempenho**, escolha **Automático**, **Jogo / segundo plano** ou **Turbo**. O menu mostra o uso da CPU, a quantidade de processadores lógicos e a RAM disponível. No Windows, os perfis Automático e Turbo podem extrair dois arquivos em paralelo quando o armazenamento, a carga da máquina e o espaço livre permitem. Use Jogo / segundo plano para reduzir a concorrência com outros programas.

## Menu do Explorer

Deixe marcada a opção **Adicionar o submenu MithrilZip ao Explorer** no instalador. A integração é por usuário e dispensa administrador.

Clique com o botão direito em um arquivo compactado e abra **MithrilZip**. No Windows 11, o submenu fica em **Mostrar mais opções** ou `Shift+F10`.

- **Abrir arquivo**, **Testar integridade** e **SHA-256** trabalham sobre o pacote selecionado.
- **Extrair para…** abre o seletor de pasta. **Extrair aqui** extrai no local do pacote. **Extrair para uma pasta** usa o nome do pacote.
- **Extrair aqui (inteligente)** mantém o item na pasta atual quando o pacote tem um único item na raiz. Com vários itens, cria uma pasta com o nome do pacote.
- **Compactar com MithrilZip…** aparece ao clicar com o botão direito em um arquivo ou pasta comum.

A desinstalação remove o submenu. Os rótulos seguem o idioma selecionado no instalador. [Documentação da Microsoft](https://learn.microsoft.com/en-us/windows/win32/shell/creating-static-cascading-menus)

## Formatos e senhas

- **Criar** — ZIP, 7z, TAR, TAR.GZ, TAR.BZ2, TAR.XZ e WIM.
- **Abrir, testar e extrair** — ZIP/ZIPX, 7z, RAR/RAR5, TAR e variantes compactadas, GZIP, BZIP2, XZ, Zstandard, CAB, ISO, WIM e outros formatos reconhecidos pelo 7-Zip. Para arquivos em vários volumes, selecione o primeiro e mantenha todos na mesma pasta. [Formatos do 7-Zip](https://www.7-zip.org/)
- **Senhas** — a janela de criação permite criptografar ZIP e 7z. Com 7z também é possível esconder os nomes dos arquivos. A criação de ZIP com senha usa caracteres ASCII imprimíveis.
- A extração do app pede outro destino em caso de conflito. O Explorer cuida de conflitos durante a colagem. Links e outros itens especiais são recusados na extração. O motor propaga a marca de origem da internet no Windows.

## Linux

A interface e o núcleo Rust foram preparados para Linux com a CLI `7zz`. O repositório inclui um [menu de serviço do Dolphin](../integration/linux/mithrilzip-dolphin.desktop) com as ações de arquivo compactado. O instalador oficial e a integração de cópia de arquivos foram desenvolvidos para Windows. Veja os passos de compilação e integração em [docs/dev.md](dev.md).

## Créditos

O MithrilZip é um projeto independente mantido por RafaelSannn. A interface em Rust e os ícones de formatos foram desenvolvidos para o aplicativo. [Perfil do mantenedor no GitHub](https://github.com/RafaelSannn)

- **Motor e Framework:** **7-Zip** de Igor Pavlov (binários oficiais, `7z2606-src.7z` e avisos GNU LGPL / BSD / unRAR em `engine/`, [Licença do 7-Zip](https://www.7-zip.org/license.txt)); **NanaZip** da M2-Team e colaboradores (MIT, referência para fluxos do Explorer, [Projeto NanaZip](https://github.com/M2Team/NanaZip)); **egui & eframe** de Emil Ernerfeldt (MIT / Apache-2.0, [egui](https://github.com/emilk/egui)).
- **Ícones:** [Phosphor Icons](https://github.com/phosphor-icons/core) (MIT) integrados via [egui-phosphor](https://github.com/amPerl/egui-phosphor) (MIT / Apache-2.0).
- **Paletas e Temas:** **Dracula** por Zeno Rocha & colaboradores (MIT, [draculatheme.com](https://draculatheme.com)); **Nord Frost** por Sven Greb / Arctic Ice Studio (MIT, [nordtheme.com](https://www.nordtheme.com)); **Catppuccin Mocha** pela comunidade Catppuccin (MIT, [catppuccin.com](https://catppuccin.com)); **Solarized Dark** por Ethan Schoonover (MIT, [ethanschoonover.com/solarized](https://ethanschoonover.com/solarized/)); **Paul Tol – Muted** por Paul Tol (SRON, paletas acessíveis para daltonismo, [sronpersonalpages.nl/~pault](https://sronpersonalpages.nl/~pault/)). **Temas originais / adaptados do projeto:** *Liquid Glass*, *Liquid Glass Dark*, *Cyberpunk (Conforto Protanopia)* e *Arcane (Conforto Protanopia)*.
