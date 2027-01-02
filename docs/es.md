# MithrilZip en español

MithrilZip es un gestor de archivos comprimidos en Rust para Windows y Linux con **Motor Híbrido paralelo**, integración nativa con el Explorador de Windows y KDE Dolphin, y **cero telemetría**.

[Página del proyecto](https://rafaelsannn.github.io/MithrilZip/es.html) · [English README](../README.md) · [Português (BR)](pt-br.md) · [Benchmarks](benchmarks.md) · [Galería de temas](../README.md#themes) · [Desarrollo](dev.md)

## Descarga

- **Windows x64:** instala con **WinGet** (`winget install RafaelSannn.MithrilZip`) o descarga [MithrilZip-Setup-win-x64.exe](https://github.com/RafaelSannn/MithrilZip/releases/latest/download/MithrilZip-Setup-win-x64.exe) (instalación por usuario sin administrador, 7-Zip incluido, menú del Explorador y auto-actualización con SHA-256).
- **Linux x64:** descarga el **AppImage universal** (`zstd`, actualización atómica) o el **tarball portátil** con `./install.sh` (sin `sudo`, iconos MIME y menús de KDE Dolphin) en [GitHub Releases](https://github.com/RafaelSannn/MithrilZip/releases) y verifica con `SHA256SUMS.txt`.

## Novedades de 0.11.3

- **Motor Híbrido ampliado en Rust puro (`#[forbid(unsafe_code)]`):**
  - **ZIP Nivel 2:** enrutamiento por magic bytes (incluyendo `.apk`, `.jar`, `.epub`, `.docx` y ZIPs renombrados), Zstd-in-ZIP y edición directa sin recomprimir — logrando **9,20×** al listar 10.000 archivos `.zip` (7,9 ms), **17,99×** al extraer 256 MiB `.zip` (29,0 ms) y **112,44×** en Vista rápida sin subprocesos (1,3 ms para 50 lecturas) frente a `7zz`.
  - **Flujos `.tar.*` de una sola pasada + `lz4`/`brotli`:** extracción en una pasada (`166,9 ms` en 256 MiB `.tar.zst`, **1,53×** vs `7zz` y **2,06×** vs `ark -b`), con soporte nativo para `.gz`, `.bz2`, `.xz`, `.zst`, `.lz4` y `.br` (con `BombGuardReader` y respaldo automático a `7zz` en `.xz`/`.bz2` > 8 MiB).
  - **`.7z` nativo con corte por benchmark:** listado (**3,77×**), vista rápida no sólida (**3,43×**) y extracción no sólida (**6,54×**) en Rust puro; `.7z` sólido, vista rápida profunda (> 4 MiB), cifrado y BCJ2 delegan automáticamente a `7zz`.
  - **Contenedores por `seek` (`.iso`/`.udf`, `.deb`, `.cab`):** listado, Vista rápida parcial sin extraer el contenedor completo y extracción nativa para ISO 9660/UDF (`hadris-iso`/`hadris-udf`), `.deb` (`ar` + motor `.tar.*`) y `.cab` (Store/MSZIP/LZX, con `BombGuard` por archivo, restauración de `mtime` y respaldo a `7zz` en Quantum/divididos/carpetas sólidas grandes). `.rar`/`.rar5`, `.wim`/`.esd` y `.dmg` permanecen en `7zz`. Ver [benchmarks](benchmarks.md).
- **Edición directa dentro del paquete:** haz clic derecho dentro de un archivo abierto para **Vista rápida** (`Space` / `Ctrl+P`), **Abrir en aplicación externa / Abrir con…**, **Renombrar…** (`F2`), **Quitar del archivo** (`Del`), **Cortar / Copiar / Pegar** (`Ctrl+X`/`Ctrl+C`/`Ctrl+V`, internamente y con el Explorador/Dolphin) y **Añadir archivos/carpeta…** (`Alt+A`) en la subcarpeta actual. Activa columnas técnicas opcionales (**Tasa %**, **CRC**, **Método**, **Modo**) y consulta el panel plegable **Comentario** cuando exista. Los formatos de solo lectura (`.rar`, `.iso`, `.deb`, `.cab`, volúmenes divididos) desactivan la escritura con una nota explicativa.
- **Extract Smart dinámico:** analiza la raíz útil ignorando archivos basura del SO (`__MACOSX`, `.DS_Store`, `Thumbs.db`, `desktop.ini`): extrae directamente con `1` elemento útil o `2` archivos sueltos en la raíz, y crea una subcarpeta limpia (eliminando sufijos compuestos como `.tar.gz`, `.tar.zst`, `.part1.rar`, `.7z.001`) con `3+` elementos o `2` elementos que incluyan una carpeta.
- **Auto-actualización interactiva con SHA-256:** aviso discreto en la parte superior con **Actualizar ahora**, barra de progreso real `0% → 100%` con botón **Cancelar**, validación obligatoria contra `SHA256SUMS.txt`, límite de descompresión (`384 MiB`) en el tarball Linux, bloqueo si hay una tarea activa, reemplazo atómico y reinicio automático en **AppImage**, **`~/.local/`** (sin error `ETXTBSY`) y **Windows** (`/RELAUNCH`). Las instalaciones de solo lectura se detectan antes de descargar.
- **Integración nativa y temas:** menús contextuales ordenados con iconos propios en Explorador y KDE Dolphin, tarjeta compacta silenciosa para extracciones/compresiones rápidas, **11 temas incluidos** (incluyendo *Liquid Glass*, *Dracula*, *Nord Frost*, *Catppuccin Mocha*, *Solarized Dark* y 3 temas *Confort Protanopia*) + modo *Del sistema*. Ver la [galería de temas](../README.md#themes).

## Uso rápido

1. Pulsa **Abrir archivo** (`Ctrl+O`) o arrastra un paquete a la ventana.
2. Selecciona los archivos o carpetas deseados y pulsa `Ctrl+C`, luego `Ctrl+V` en tu gestor de archivos (`wl-copy` / `xclip` / `xsel` en Linux, portapapeles nativo en Windows).
3. Pulsa `Space` o `Ctrl+P` para previsualizar texto, código, registros o imágenes sin crear archivos temporales en disco.
4. Desde terminal también dispones de `mithrilzip --version`, `mithrilzip --help` y `--batch-cli`.

## Seguridad, Licencias y Apoyo

- **Licencia (`GPL-3.0-only` desde `v0.10.0`; hasta `v0.9.1` bajo MIT):** [LICENSE](../LICENSE) · **Marca e identidad visual:** [TRADEMARKS.md](../TRADEMARKS.md) · **Licencias de terceros (7-Zip LGPL/unRAR y crates Rust):** [THIRD_PARTY_LICENSES.md](../THIRD_PARTY_LICENSES.md)
- **Política de seguridad y cero telemetría:** [SECURITY.md](../SECURITY.md) · **Contribuir:** [CONTRIBUTING.md](../CONTRIBUTING.md)
- **Apoyo independiente:** puedes apoyar el proyecto en [Ko-fi](https://ko-fi.com/rafaelsannn).
