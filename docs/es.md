# MithrilZip en español

MithrilZip es un gestor de archivos comprimidos escrito en Rust. Ejecuta el instalador de Windows y abre MithrilZip desde Inicio. Selecciona **Español** en el selector de idioma. [Descargar MithrilZip](https://github.com/RafaelSannn/MithrilZip/releases/latest/download/MithrilZip-Setup-win-x64.exe)

1. Pulsa **Abrir archivo** o `Ctrl+O`.
2. Selecciona los archivos o carpetas que quieras copiar y pulsa `Ctrl+C`.
3. Después de la confirmación, deja MithrilZip abierto y pega con `Ctrl+V` en una carpeta del Explorador. La extracción empieza al pegar. Si tarda, una ventana muestra el porcentaje y ofrece el botón **Cancelar**.

También puedes extraer el contenido completo o la selección, crear un archivo y comprobar su integridad. Los ZIP, 7z y TAR comunes admiten edición. RAR y otros formatos compatibles con 7-Zip admiten lectura y extracción.

Cuando hay una versión estable nueva en GitHub, la aplicación descarga el instalador y verifica su SHA-256. Después de que terminen las operaciones y el portapapeles deje de contener una selección de MithrilZip, la aplicación se cierra tras 15 segundos de inactividad para instalar la actualización. En **Actualizaciones**, puedes pulsar **Buscar ahora** o desactivar **Cerrar y actualizar automáticamente**.

Selecciona el submenú del Explorador durante la instalación. En Windows 11, aparece en **Mostrar más opciones**. Puedes desinstalar MithrilZip desde **Configuración → Aplicaciones → Aplicaciones instaladas** para quitar también el submenú.

A partir de la versión 0.3.4, el selector de idioma ofrece la opción **Del sistema** y el Explorador puede mostrar iconos por formato. El Explorador muestra estos iconos cuando MithrilZip es la aplicación predeterminada para ese formato.

En **Configuración → Tema** puedes seguir al sistema o elegir Claro, Oscuro, Dracula, Nord Frost, Catppuccin Mocha, Solarized Dark, Cyberpunk (Confort Protanopia), Arcane (Confort Protanopia), Paul Tol – Muted (Confort Protanopia), Liquid Glass o Liquid Glass Dark. Los temas Confort Protanopia combinan acentos accesibles de alto contraste con texto e iconos para distinguir estados. Liquid Glass ofrece un vidrio esmerilado claro en tono menta esmeralda, y Liquid Glass Dark aporta su contraparte oscura en esmeralda. Ambos usan Acrylic en sistemas Windows compatibles y un degradado opaco cuando el desenfoque no está disponible o el alto contraste de Windows está activo.

**Configuración → Formatos predeterminados** te permite elegir extensiones compatibles (`.zip`, `.rar`, `.7z`, `.tar`, `.gz`, `.xz`, `.zst`, `.iso`, `.cab`, `.wim` y más) con accesos rápidos (**Más usados**, **Seleccionar todos**, **Deseleccionar todos**), registrarlas por usuario en `HKCU` sin permisos de administrador, consultar el estado real en Windows (`Predeterminado` / `Registrado`) y abrir **Aplicaciones predeterminadas** directamente cuando Windows requiera confirmar `UserChoice`.

En **Configuración → Rendimiento** puedes elegir **Automático**, **Juego / segundo plano** o **Turbo**. En Windows, los perfiles Automático y Turbo pueden extraer dos archivos a la vez cuando la carga del equipo, la memoria y el almacenamiento lo permiten. El perfil de juego reduce la prioridad del motor de extracción.

En la versión 0.4.0 puedes arrastrar varios archivos comprimidos o elegir **Extraer en lote**. Escoge un destino para que cada archivo se extraiga en su propia carpeta. El menú **Enviar a** del Explorador también ofrece extracción en lote y compresión rápida en ZIP y 7z.

## Créditos

- **Motor y Framework:** [7-Zip](https://www.7-zip.org/license.txt) de Igor Pavlov (GNU LGPL / BSD / unRAR), [NanaZip](https://github.com/M2Team/NanaZip) de M2-Team y colaboradores (MIT, referencia de flujos del Explorador) y [egui & eframe](https://github.com/emilk/egui) de Emil Ernerfeldt (MIT / Apache-2.0).
- **Iconos:** [Phosphor Icons](https://github.com/phosphor-icons/core) (MIT) mediante [egui-phosphor](https://github.com/amPerl/egui-phosphor) (MIT / Apache-2.0).
- **Paletas y Temas:** [Dracula](https://draculatheme.com) (Zeno Rocha y colaboradores, MIT), [Nord / Nord Frost](https://www.nordtheme.com) (Sven Greb / Arctic Ice Studio, MIT), [Catppuccin Mocha](https://catppuccin.com) (comunidad Catppuccin, MIT), [Solarized Dark](https://ethanschoonover.com/solarized/) (Ethan Schoonover, MIT) y [Paul Tol – Muted](https://sronpersonalpages.nl/~pault/) (Paul Tol, SRON). *Liquid Glass*, *Liquid Glass Dark*, *Cyberpunk (Confort Protanopia)* y *Arcane (Confort Protanopia)* son paletas propias o adaptadas para accesibilidad en MithrilZip.

[Página del proyecto](https://rafaelsannn.github.io/MithrilZip/es.html) · [Português](pt-br.md) · [English](../README.md) · [Compilación y desarrollo](dev.md)
