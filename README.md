<div align="center">

# SansiHUD

**Monitor de rendimiento en pantalla (*overlay*) ultraligero para juegos en Windows.**  
Diseña tu HUD en vivo desde el navegador, úsalo en tus juegos sin inyectar DLLs y llévalo directo a OBS Studio.

[![Última versión](https://img.shields.io/github/v/release/Sansiraka/SansiHUD?label=Release&color=22c55e)](https://github.com/Sansiraka/SansiHUD/releases/latest)
[![Descargas](https://img.shields.io/github/downloads/Sansiraka/SansiHUD/total?label=Descargas&color=38bdf8)](https://github.com/Sansiraka/SansiHUD/releases)
[![Plataforma](https://img.shields.io/badge/Windows-10%2F11%20x64-0078D6?logo=windows&logoColor=white)](https://github.com/Sansiraka/SansiHUD/releases/latest)
[![Licencia](https://img.shields.io/github/license/Sansiraka/SansiHUD?label=Licencia&color=a855f7)](LICENSE)

[**⬇️ Descargar última versión**](https://github.com/Sansiraka/SansiHUD/releases/latest) · [**✨ Características**](#-qué-hace-especial-a-sansihud) · [**🚀 Cómo empezar**](#-cómo-empezar-en-3-pasos) · [**❓ Preguntas frecuentes**](#-preguntas-frecuentes)

</div>

<p align="center">
  <img src="docs/images/editor-esports.png" alt="Editor visual de SansiHUD con la escena eSports y telemetría en vivo" width="100%" />
</p>

<p align="center">
  <sub><em>Capturas obtenidas en modo de demostración (<code>--simulate</code>) con la versión v1.0.1.</em></sub>
</p>

---

## 🎯 ¿Qué es SansiHUD?

**SansiHUD** muestra en pantalla tus **FPS, frametime, uso y temperaturas de CPU/GPU, VRAM, RAM y estadísticas de red en tiempo real** mientras juegas, con un impacto mínimo en el rendimiento de tu PC.

A diferencia de otros monitores pesados o llenos de menús confusos, SansiHUD se instala en segundos (el instalador pesa menos de **3 MB**), se oculta automáticamente fuera de tus juegos y te deja **personalizar cada detalle arrastrando elementos en un editor visual en vivo**.

---

## ✨ ¿Qué hace especial a SansiHUD?

- **🪶 Ultraligero y sin lag:** aplicación nativa de apenas ~2.8 MB (`sansihud.exe`) con renderizado directo en pantalla para mantener el consumo de CPU, RAM y GPU al mínimo.
- **🛡️ Pensado para juegos con Anti-Cheat:** por defecto **no inyecta ninguna DLL** en tus juegos. Captura los FPS mediante los eventos nativos de Windows (ETW) y dibuja en una ventana transparente que deja pasar todos los clics. Detecta automáticamente si el juego está en *Ventana sin bordes* o *Pantalla completa exclusiva* y su API gráfica, e incluye un modo adaptativo opcional (*opt-in*) para juegos DX11 x64 sin Anti-Cheat.
- **🎮 Solo aparece cuando juegas:** se oculta automáticamente en el escritorio y se muestra al abrir un juego. Incluye un selector de aplicaciones activas (`Nombre (proceso.exe)`) para **excluir con un clic cualquier programa** donde no quieras ver el overlay (o marcar juegos extra).
- **🎨 Editor visual en vivo:** abre `http://127.0.0.1:4848` desde la bandeja del sistema para arrastrar widgets, cambiar colores, fuentes, opacidad, tamaños, barras y alertas de temperatura o FPS **al instante** sobre un lienzo proporcional a tu monitor.
- **🖥️ Listo para multimonitor:** detecta automáticamente el monitor donde corre el juego activo, o te deja fijar el principal u otra pantalla.
- **📡 Telemetría de red integrada:** además de hardware y FPS, supervisa tu **ping (ms)**, **pérdida de paquetes (%)** y **velocidad de bajada/subida (Mbps)**.
- **🎬 Compatible con OBS Studio:** incluye una vista transparente (`/obs`) lista para añadir como *Fuente de Navegador* en tus directos o grabaciones, sincronizada en tiempo real con tu escena activa.
- **🔔 Alertas visuales por umbral:** cambia el color de cualquier métrica automáticamente cuando supera un límite de aviso o crítico (ideal para detectar caídas de FPS, picos de ping o altas temperaturas).
- **🔒 100% local y sin cuentas:** no pide registro ni sube tus escenas o métricas a la nube. Todo se guarda en tu equipo.

---

## ⬇️ Descargar

Ve a [**Releases**](https://github.com/Sansiraka/SansiHUD/releases/latest) y elige la opción que prefieras para **Windows 10/11 (64 bits)**:

| Archivo | Tamaño aprox. | Recomendado para |
| :--- | :---: | :--- |
| **`SansiHUD-Setup-v1.2.0.exe`** | ~2.9 MB | **La mayoría de usuarios.** Asistente gráfico con opción de inicio automático con Windows y soporte opcional para temperatura de CPU (PawnIO). |
| **`SansiHUD-v1.2.0-Windows-x64.zip`** | ~1.4 MB | **Uso portátil** o instalación en 1 clic (`Instalar_SansiHUD.bat`) sin asistente gráfico. |
| **`SHA256SUMS.txt`** | < 1 KB | Verificar la integridad de las descargas con suma SHA-256. |

> [!TIP]
> El instalador mantiene desmarcado por defecto el componente opcional `sansihud_hook.dll` (solo útil para juegos antiguos DirectX 11 x64 en *Fullscreen Exclusivo* sin Anti-Cheat) para mayor seguridad y para reducir falsos positivos de antivirus.

---

## 🚀 Cómo empezar en 3 pasos

1. **Instala o extrae SansiHUD** descargándolo desde [Releases](https://github.com/Sansiraka/SansiHUD/releases/latest).
   - *Si Windows SmartScreen muestra un aviso*, haz clic en **Más información → Ejecutar de todas formas** (ver [por qué ocurre](#-preguntas-frecuentes)).
2. **Abre el editor visual:** haz **doble clic** en el icono de **SansiHUD** en la bandeja del sistema (junto al reloj) para abrir `http://127.0.0.1:4848` en tu navegador. Elige una escena o personaliza la tuya.
3. **Empieza a jugar:** el overlay aparecerá automáticamente dentro de tus juegos.
   - **`F9`** → Mostrar / ocultar el overlay.
   - **`F10`** → Cambiar entre tus escenas guardadas.

*(Ambos atajos y la lista de aplicaciones excluidas son editables en vivo desde **Configuración** en el editor.)*

---

## 🧩 5 escenas listas para usar

Cambiar de estilo toma un segundo. Todas las escenas se pueden duplicar, editar, exportar o importar en JSON:

| Escena | Estilo | Qué incluye |
| :--- | :--- | :--- |
| **Barra Inline Gaming (Transparente)** | Minimalista, sin fondo | `FPS`, uso y temperatura de `CPU`/`GPU`, `RAM` en una sola línea limpia. |
| **eSports** | Inline extendida con red | Todo lo anterior más `PING`, `LOSS`, velocidad de bajada `↓` y subida `↑`. |
| **Esports Minimalista** | Tarjeta compacta | `FPS`, `Frametime`, `1% Low` y gráfica de fluidez en tiempo real. |
| **Telemetría Completa + Gráfica** | Panel detallado | Juego activo, barras de uso, `FPS`, `1% Low`, `GPU`, `VRAM`, consumo (`W`), `CPU`, `RAM` y gráfica de *frametime*. |
| **Barra Superior Compacta** | Franja horizontal | `FPS`, `FT`, `GPU`, `TEMP`, `CPU` y `RAM` en una barra discreta. |

### Vista previa de overlays

**Barra Inline Gaming (Transparente):**

![Barra Inline Gaming (Transparente)](docs/images/obs-barra-inline.png)

**eSports (con ping, pérdida y velocidad de red):**

![Escena eSports con métricas de red](docs/images/obs-esports.png)

**Esports Minimalista (vista `/obs` transparente):**

![Esports Minimalista](docs/images/obs-esports-minimal.png)

**Barra Superior Compacta:**

![Barra Superior Compacta](docs/images/obs-top-bar.png)

**Telemetría Completa + Gráfica (vista `/obs` transparente):**

![Telemetría Completa + Gráfica](docs/images/obs-telemetria.png)

---

## 📊 24 métricas combinables

Arma tu HUD exactamente con lo que necesitas:

- **Fluidez en juego:** FPS, Frametime (`ms`), `1% Low`, `0.1% Low` y Gráfica de Frametime.
- **CPU:** uso (`%`), temperatura (`°C`)\* y frecuencia (`MHz`).
- **GPU:** uso (`%`), temperatura (`°C`), Hotspot (`°C`), consumo (`W`), frecuencia (`MHz`), VRAM (`GB` y `MB`).
- **Memoria:** RAM usada (`GB` y `MB`).
- **Red en vivo:** Ping / latencia (`ms`), pérdida de paquetes (`%`), bajada (`Mbps`) y subida (`Mbps`).
- **Utilidad:** nombre del juego activo, texto personalizado y separador `|`.

*\*La lectura directa de temperatura de CPU utiliza el driver firmado opcional **PawnIO** (puedes marcar su instalación en el asistente) y también admite respaldo desde **HWiNFO Shared Memory** o **LibreHardwareMonitor**.*

---

## 🎨 Editor visual y personalización

Desde el editor local en tu navegador (`http://127.0.0.1:4848`) puedes:

- **Arrastrar y soltar** el bloque del overlay por todo el monitor (o moverlo con las flechas del teclado; `Shift` = 10 px) y usar la **Lupa HUD** para ajustar detalles finos sin cambiar su tamaño real.
- Elegir fondo **transparente o sólido**, opacidad, **sombra de lectura**, fuente (`Bahnschrift`, `Segoe UI`, `Consolas`, `Calibri` o `Arial`) y tasa de refresco (`1–15 Hz`).
- Configurar cada elemento por separado: etiqueta, unidad, dos puntos, barra de progreso, decimales, color y umbrales de aviso/crítico.
- Usar **atajos de posición** (esquinas, bordes superiores/inferiores o centro exacto) y elegir en qué **monitor** mostrar el overlay.
- **Respaldar o compartir** tus escenas copiando o pegando su JSON.

<p align="center">
  <img src="docs/images/editor-telemetria-completa.png" alt="Editor visual de SansiHUD editando la escena Telemetría Completa + Gráfica" width="100%" />
</p>

---

## 🎬 Usar SansiHUD en OBS Studio

1. Mantén **SansiHUD** abierto.
2. En OBS Studio, añade una nueva fuente de tipo **Navegador** (*Browser Source*).
3. Configura la URL como **`http://127.0.0.1:4848/obs`** y ajusta el ancho y alto al tamaño de tu HUD.

La vista `/obs` tiene fondo transparente y se actualiza en vivo cada vez que cambias de escena o ajustas un widget.

---

## ⌨️ Atajos y bandeja del sistema

- **`F9`:** mostrar / ocultar el overlay en pantalla.
- **`F10`:** alternar entre tus escenas guardadas.
- **Atajos personalizables:** desde **Configuración** puedes usar `F1–F12`, letras/números, `Insert`, `Home`, `End`, `Delete`, `PageUp`/`PageDown`, `Space` y modificadores (`Ctrl`, `Alt`, `Shift`).
- **Icono en la bandeja del sistema:** doble clic abre el editor; clic derecho da acceso rápido a mostrar/ocultar, *Solo en juegos*, cambiar escena, iniciar con Windows, reiniciar como Administrador o salir.

---

## ❓ Preguntas frecuentes

<details>
<summary><strong>¿Es seguro usarlo en juegos con Anti-Cheat (Valorant, CS2, Fortnite, Apex, etc.)?</strong></summary>

Sí en su modo predeterminado: SansiHUD **no inyecta DLLs ni modifica la memoria del juego**. Lee los datos de cuadros mediante el sistema nativo de eventos de Windows (ETW) y dibuja en una ventana transparente independiente.

El componente opcional `sansihud_hook.dll` (desmarcado por defecto en el instalador) está pensado **únicamente** para juegos antiguos DirectX 11 de 64 bits sin Anti-Cheat en *Fullscreen Exclusivo*, e incluye una lista de bloqueo automático para procesos protegidos conocidos.
</details>

<details>
<summary><strong>¿Por qué Windows SmartScreen muestra “Windows protegió su PC”?</strong></summary>

Porque las versiones actuales aún no cuentan con un certificado de firma digital comercial. Al instalar por primera vez puedes pulsar **Más información → Ejecutar de todas formas**, y si deseas comprobar la integridad del archivo puedes compararlo con `SHA256SUMS.txt` en la misma página de [Releases](https://github.com/Sansiraka/SansiHUD/releases/latest).
</details>

<details>
<summary><strong>¿Por qué no aparecen los FPS reales?</strong></summary>

Windows restringe la lectura de eventos de presentación de cuadros (ETW). Tienes dos opciones:
1. Ejecutar **SansiHUD como Administrador**, **o**
2. Añadir tu usuario una sola vez al grupo *Performance Log Users* desde PowerShell como Administrador y volver a iniciar sesión:

```powershell
Add-LocalGroupMember -SID "S-1-5-32-559" -Member "$env:USERNAME"
```
</details>

<details>
<summary><strong>¿Por qué no aparece la temperatura de mi CPU?</strong></summary>

SansiHUD funciona sin drivers extra para FPS, GPU, RAM y red. Para leer la temperatura de la CPU de forma directa necesita:
1. Tener instalado el driver firmado opcional **PawnIO** ([pawnio.eu](https://pawnio.eu/) o marcando la opción en el instalador),
2. Mantener la carpeta `modules\` junto a `sansihud.exe`, y
3. Ejecutar SansiHUD como Administrador.

Alternativamente, detecta de forma automática sensores si ya usas **HWiNFO** (Shared Memory) o **LibreHardwareMonitor** (servidor HTTP en `127.0.0.1:8085`).
</details>

<details>
<summary><strong>¿Qué compatibilidad tiene el Hook DX11 opcional?</strong></summary>

El componente opcional `sansihud_hook.dll` solo es compatible con juegos **DirectX 11 de 64 bits (x64)** sin Anti-Cheat. No soporta juegos de 32 bits (x86) ni DirectX 12, Vulkan u OpenGL en *Fullscreen Exclusivo*. Para la gran mayoría de juegos modernos en modo *Ventana sin bordes* (*Borderless Windowed*), **no lo necesitas**.
</details>

<details>
<summary><strong>¿El editor web es accesible desde Internet u otros equipos?</strong></summary>

No. El servidor integrado solo escucha localmente en `127.0.0.1` (tu propio PC) y protege las peticiones contra accesos cruzados desde otras pestañas del navegador.
</details>

<details>
<summary><strong>¿Dónde se guardan mis escenas y registros? ¿Cómo lo desinstalo?</strong></summary>

- **Escenas y configuración:** `%LOCALAPPDATA%\SansiHUD\config.json`
- **Registros de diagnóstico (logs):** `%LOCALAPPDATA%\SansiHUD\logs\sansihud.log`
- **Desinstalar:** desde **Configuración de Windows → Aplicaciones**, el acceso directo *Desinstalar SansiHUD* del Menú Inicio o `Desinstalar_SansiHUD.bat` (en la versión portátil).
</details>

---

## 🛠️ ¿Eres desarrollador?

El código fuente está abierto bajo licencia MIT. Si quieres revisar la arquitectura del proyecto, los endpoints de la API local, las opciones de línea de comandos, cómo compilar desde cero o ejecutar los tests, consulta la [**Guía de Desarrollo**](docs/DESARROLLO.md).

¿Encontraste un problema o tienes una sugerencia? Abre un [*issue* en GitHub](https://github.com/Sansiraka/SansiHUD/issues).

---

## 📄 Licencia y créditos

- **SansiHUD** se distribuye bajo licencia **MIT** (ver [LICENSE](LICENSE)).
- Los módulos binarios en `modules\` (`IntelMSR.bin`, `AMDFamily17.bin`) pertenecen a **PawnIO.Modules** bajo licencia **LGPL-2.1-or-later** (ver [modules/COPYING](modules/COPYING)).
- El driver opcional **PawnIO** no se redistribuye con SansiHUD y se instala desde su fuente oficial bajo su propia licencia (**GPL-2.0-or-later** con excepciones del autor).
- Detalle completo de licencias y atribuciones en [packaging/LICENCIAS.txt](packaging/LICENCIAS.txt).
