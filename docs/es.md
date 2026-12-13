# MithrilZip en español

MithrilZip es un gestor de archivos comprimidos escrito en Rust para Windows y Linux. En Windows ejecuta el instalador y abre MithrilZip desde Inicio; en Linux x64 ejecuta el **AppImage** o extrae el tarball portátil y corre `./install.sh` (sin `sudo`). Selecciona **Español** en el selector de idioma. [Descargar para Windows](https://github.com/RafaelSannn/MithrilZip/releases/latest/download/MithrilZip-Setup-win-x64.exe) · [Todas las descargas (Windows y Linux)](https://github.com/RafaelSannn/MithrilZip/releases)

1. Pulsa **Abrir archivo** o `Ctrl+O`.
2. Selecciona los archivos o carpetas que quieras copiar y pulsa `Ctrl+C`.
3. Después de la confirmación, deja MithrilZip abierto y pega con `Ctrl+V` en una carpeta del Explorador o de tu gestor de archivos en Linux (`wl-copy` / `xclip` / `xsel`). En Windows, la extracción empieza al pegar y una ventana muestra el porcentaje con el botón **Cancelar**.

También puedes extraer el contenido completo o la selección, pulsar **`Space`** (o **Vista rápida**) para previsualizar textos, código, registros e imágenes (`.png`, `.jpg`, `.bmp`, `.ico`) sin crear archivos temporales en disco, crear un archivo y comprobar su integridad. Los ZIP, 7z y TAR comunes admiten edición. RAR y otros formatos compatibles con 7-Zip admiten lectura y extracción.

Cuando hay una versión estable nueva en GitHub, en Windows la aplicación descarga el instalador, verifica su SHA-256 y se cierra tras 15 segundos de inactividad para instalarlo; en Linux, al ejecutarse desde un **AppImage** (comprimido en `zstd`) con permisos de escritura, descarga en un archivo temporal en el mismo directorio, valida el SHA-256, reemplaza el `.AppImage` de forma atómica y muestra **Reiniciar ahora** (las instalaciones portátiles o de solo lectura muestran el enlace a la release). En **Actualizaciones**, puedes pulsar **Buscar ahora** o desactivar las comprobaciones automáticas.

Selecciona el submenú del Explorador durante la instalación. En Windows 11, aparece en **Mostrar más opciones**. Puedes desinstalar MithrilZip desde **Configuración → Aplicaciones → Aplicaciones instaladas** para quitar también el submenú.

A partir de la versión 0.3.4, el selector de idioma ofrece la opción **Del sistema** y MithrilZip incluye iconos propios por formato tanto en el Explorador de Windows (al asociarlo como predeterminado) como en Linux (instalados por `./install.sh` mediante `shared-mime-info`; usa `--no-mime-icons` si prefieres mantener los iconos de tu tema).

En **Configuración → Tema** puedes seguir al sistema (incluyendo el portal XDG en Linux) o elegir Claro, Oscuro, Dracula, Nord Frost, Catppuccin Mocha, Solarized Dark, Cyberpunk (Confort Protanopia), Arcane (Confort Protanopia), Paul Tol – Muted (Confort Protanopia), Liquid Glass o Liquid Glass Dark. Los temas Confort Protanopia combinan acentos accesibles de alto contraste con texto e iconos para distinguir estados. Liquid Glass ofrece un vidrio esmerilado claro en tono menta esmeralda, y Liquid Glass Dark aporta su contraparte oscura en esmeralda. Ambos usan Acrylic en sistemas Windows compatibles y un degradado opaco cuando el desenfoque no está disponible o el alto contraste está activo.

**Configuración → Formatos predeterminados** te permite elegir extensiones compatibles (`.zip`, `.rar`, `.7z`, `.tar`, `.gz`, `.xz`, `.zst`, `.iso`, `.cab`, `.wim` y más) con accesos rápidos (**Más usados**, **Seleccionar todos**, **Deseleccionar todos**) sin permisos de administrador: en Windows registra en `HKCU`, consulta el estado real (`Predeterminado` / `Registrado`) y abre **Aplicaciones predeterminadas** cuando requiera confirmar `UserChoice`; en Linux aplica asociaciones por usuario con `xdg-mime` / `mimeapps.list` y permite instalar o actualizar los menús de servicio de KDE Dolphin.

En **Configuración → Rendimiento** puedes elegir **Automático**, **Juego / segundo plano** o **Turbo**. En Windows y Linux, los perfiles Automático y Turbo pueden extraer dos archivos a la vez cuando la carga del equipo, la memoria y el almacenamiento rápido (SSD/NVMe) lo permiten. El perfil de juego reduce la prioridad del motor de extracción.

En el navegador integrado, la barra lateral de **Acceso rápido** carga automáticamente tus carpetas fijadas del sistema (Acceso rápido de Windows, favoritos de KDE Dolphin `user-places.xbel` y marcadores GTK en Linux). En Linux también dispone de papelera FreeDesktop y menús contextuales de KDE Dolphin para abrir, extraer (incluyendo en lote), verificar y comprimir.

En la versión 0.4.0 puedes arrastrar varios archivos comprimidos o elegir **Extraer en lote**. Escoge un destino para que cada archivo se extraiga en su propia carpeta. El menú **Enviar a** del Explorador también ofrece extracción en lote y compresión rápida en ZIP y 7z.

## Créditos

- **Motor y Framework:** [7-Zip](https://www.7-zip.org/license.txt) de Igor Pavlov (GNU LGPL / BSD / unRAR), [NanaZip](https://github.com/M2Team/NanaZip) de M2-Team y colaboradores (MIT, referencia de flujos del Explorador) y [egui & eframe](https://github.com/emilk/egui) de Emil Ernerfeldt (MIT / Apache-2.0).
- **Iconos:** [Phosphor Icons](https://github.com/phosphor-icons/core) (MIT) mediante [egui-phosphor](https://github.com/amPerl/egui-phosphor) (MIT / Apache-2.0).
- **Paletas y Temas:** [Dracula](https://draculatheme.com) (Zeno Rocha y colaboradores, MIT), [Nord / Nord Frost](https://www.nordtheme.com) (Sven Greb / Arctic Ice Studio, MIT), [Catppuccin Mocha](https://catppuccin.com) (comunidad Catppuccin, MIT), [Solarized Dark](https://ethanschoonover.com/solarized/) (Ethan Schoonover, MIT) y [Paul Tol – Muted](https://sronpersonalpages.nl/~pault/) (Paul Tol, SRON). *Liquid Glass*, *Liquid Glass Dark*, *Cyberpunk (Confort Protanopia)* y *Arcane (Confort Protanopia)* son paletas propias o adaptadas para accesibilidad en MithrilZip.

[Página del proyecto](https://rafaelsannn.github.io/MithrilZip/es.html) · [Português](pt-br.md) · [English](../README.md) · [Compilación y desarrollo](dev.md)
