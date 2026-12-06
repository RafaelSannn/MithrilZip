# MithrilZip en español

MithrilZip es un gestor de archivos comprimidos escrito en Rust. Ejecuta el instalador de Windows y abre MithrilZip desde Inicio. Selecciona **Español** en el selector de idioma. [Descargar MithrilZip](https://github.com/RafaelSannn/MithrilZip/releases/latest/download/MithrilZip-Setup-win-x64.exe)

1. Pulsa **Abrir archivo** o `Ctrl+O`.
2. Selecciona los archivos o carpetas que quieras copiar y pulsa `Ctrl+C`.
3. Después de la confirmación, deja MithrilZip abierto y pega con `Ctrl+V` en una carpeta del Explorador. La extracción empieza al pegar. Si tarda, una ventana muestra el porcentaje y ofrece el botón **Cancelar**.

También puedes extraer el contenido completo o la selección, crear un archivo y comprobar su integridad. Los ZIP, 7z y TAR comunes admiten edición. RAR y otros formatos compatibles con 7-Zip admiten lectura y extracción.

Cuando hay una versión estable nueva en GitHub, la aplicación descarga el instalador y verifica su SHA-256. Después de que terminen las operaciones y el portapapeles deje de contener una selección de MithrilZip, la aplicación se cierra tras 15 segundos de inactividad para instalar la actualización. En **Actualizaciones**, puedes pulsar **Buscar ahora** o desactivar **Cerrar y actualizar automáticamente**.

Selecciona el submenú del Explorador durante la instalación. En Windows 11, aparece en **Mostrar más opciones**. Puedes desinstalar MithrilZip desde **Configuración → Aplicaciones → Aplicaciones instaladas** para quitar también el submenú.

A partir de la versión 0.3.4, el selector de idioma ofrece la opción **Del sistema** y el Explorador puede mostrar iconos por formato. El Explorador muestra estos iconos cuando MithrilZip es la aplicación predeterminada para ese formato.

En **Configuración → Tema** puedes seguir al sistema o elegir Claro, Oscuro, Dracula, Nord Frost, Catppuccin Mocha, Solarized Dark, Cyberpunk (Protanopia Comfort), Arcane (Protanopia Comfort), Paul Tol – Muted, Liquid Glass o Liquid Glass Dark. Los dos temas Protanopia Comfort combinan acentos azules y amarillos con texto e iconos para distinguir estados. Liquid Glass ofrece un vidrio esmerilado claro en tono menta esmeralda, y Liquid Glass Dark aporta su contraparte oscura en esmeralda. Ambos usan Acrylic en sistemas Windows compatibles y un degradado opaco cuando el desenfoque no está disponible o el alto contraste de Windows está activo.

**Configuración → Asociaciones de archivos** abre la pantalla de Windows donde puedes elegir MithrilZip como aplicación predeterminada para cada extensión.

En **Configuración → Rendimiento** puedes elegir **Automático**, **Juego / segundo plano** o **Turbo**. En Windows, los perfiles Automático y Turbo pueden extraer dos archivos a la vez cuando la carga del equipo, la memoria y el almacenamiento lo permiten. El perfil de juego reduce la prioridad del motor de extracción.

En la versión 0.4.0 puedes arrastrar varios archivos comprimidos o elegir **Extraer en lote**. Escoge un destino para que cada archivo se extraiga en su propia carpeta. El menú **Enviar a** del Explorador también ofrece extracción en lote y compresión rápida en ZIP y 7z.

[Página del proyecto](https://rafaelsannn.github.io/MithrilZip/es.html) · [Português](pt-br.md) · [English](../README.md) · [Compilación y desarrollo](dev.md)
