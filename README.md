# SansiHUD — Monitor de Rendimiento de Bajo Consumo en Rust

Monitor de rendimiento (*overlay* en pantalla) para juegos en Windows diseñado para un **consumo mínimo de CPU, RAM y GPU**, con escenas configurables en vivo desde tu navegador local, vista transparente para OBS Studio y visibilidad automática solo dentro de juegos.

## ✨ Características

- **Sin inyección por defecto (seguro frente a Anti-Cheat):** Captura FPS, *frametime*, percentiles (`1% Low` y `0.1% Low`) mediante **ETW** (`Microsoft-Windows-DXGI` y `Microsoft-Windows-D3D9`) sobre una ventana nativa transparente *click-through* con **Direct2D + DirectWrite**.
- **Sensores de hardware sin WMI:** CPU (`%`, `MHz`) y RAM vía Win32, presupuesto de VRAM vía `DXGI`, uso/VRAM vía `PDH`, métricas de GPU vía **AMD ADL2** (`atiadlxx.dll`) y **NVIDIA NVML** (`nvml.dll`), temperatura nativa de CPU mediante el driver firmado **PawnIO** (`modules/IntelMSR.bin`, `modules/AMDFamily17.bin`) y respaldo opcional a **HWiNFO Shared Memory** o **LibreHardwareMonitor HTTP** (`127.0.0.1:8085/data.json`).
- **Telemetría de red integrada:** Seguimiento por PID de conexiones públicas vía **ETW `Microsoft-Windows-Kernel-Network`** (IPv4) y tabla TCP (`GetExtendedTcpTable`), sonda **ICMP** (`IcmpSendEcho`) priorizando el servidor del juego con respaldo a `1.1.1.1` / `8.8.8.8` (evita falsos positivos de pérdida si el servidor bloquea ICMP), estimación de pérdida por retransmisiones TCP y velocidad de bajada/subida (`Mbps`) vía `GetIfEntry2` / `GetIfTable2`.
- **Hook DX11 opcional (*opt-in*):** `sansihud_hook.dll` (`crates/monitor-hook`) para juegos antiguos en *Fullscreen Exclusivo*, reutilizando el *framebuffer* pre-renderizado por memoria compartida IPC y bloqueando automáticamente procesos asociados a Anti-Cheat conocidos.
- **24 tipos de métricas (`MetricKind`):** `FPS`, `Frametime (ms)`, `1% Low`, `0.1% Low`, `Gráfica Frametime`, uso/temp/reloj de CPU, uso/temp/hotspot/consumo/reloj de GPU, `VRAM` (`GB`/`MB`), `RAM` (`GB`/`MB`), latencia (`ms`), pérdida de paquetes (`%`), red bajada/subida (`Mbps`), juego activo, texto fijo y separador `|`.
- **5 escenas predeterminadas (*presets*):**
  - *Barra Inline Gaming (Transparente)* (`barra-inline`)
  - *eSports* (`esports`, incluye métricas de red: ping, pérdida, bajada y subida)
  - *Esports Minimalista* (`esports-minimal`)
  - *Telemetría Completa + Gráfica* (`full-telemetry`)
  - *Barra Superior Compacta* (`top-bar`)
- **Editor visual local y OBS:** Servidor `axum` HTTP + WebSocket en `http://127.0.0.1:4848` con lienzo proporcional al monitor, arrastre libre `(X, Y)`, soporte multimonitor, lupa HUD, exportación/importación JSON y ruta transparente **`/obs`** para OBS Studio.
- **Integración con Windows:** Instancia única, icono en bandeja del sistema, DPI *PerMonitorV2*, aviso opcional de elevación UAC e inicio automático con Windows (tarea programada elevada `SansiHUD_Autostart` o entrada `HKCU\...\Run`).

## 🏗️ Arquitectura del Workspace

| Crate / Carpeta | Responsabilidad |
| :--- | :--- |
| `crates/monitor-core` | Modelos de configuración (`AppConfig`, `SceneProfile`, `WidgetConfig`), `MetricKind`, protocolos IPC y los 5 *presets* integrados. |
| `crates/monitor-telemetry` | Orquestador `TelemetryCollector`, captura ETW (`DXGI`, `D3D9`, `Kernel-Network`), monitor de red ICMP/ancho de banda, sensores Win32/DXGI/PDH/ADL2/NVML, lector PawnIO, lector IPC del hook y simulador. |
| `crates/monitor-overlay` | Ventana transparente *click-through*, renderizador Direct2D/DirectWrite sobre DIB 32-bit BGRA, escritor IPC y atajos globales (`F9` / `F10`). |
| `crates/monitor-hook` | DLL opcional `sansihud_hook.dll` con hook DX11 `IDXGISwapChain::Present` para *Fullscreen Exclusivo*. |
| `crates/monitor-web` | Servidor local `axum` HTTP + WebSocket, API REST y UI estática embebida (`index.html`, `app.js`, `styles.css`, `obs.html`). |
| `crates/monitor-app` | Ejecutable `sansihud.exe`: CLI, instancia única, bandeja del sistema, diálogo de elevación UAC, inicio automático e inyección *opt-in* con filtro Anti-Cheat. |
| `modules/` | Módulos externos oficiales de PawnIO.Modules (`IntelMSR.bin`, `AMDFamily17.bin`) y su licencia `LGPL-2.1-or-later` (`COPYING`). |
| `packaging/` y `scripts/` | Scripts de empaquetado (`package.ps1`), instalador gráfico Inno Setup 6 (`SansiHUD.iss`), instalador/desinstalador portátil (`.bat` + `.ps1`), `LEEME.txt` y `LICENCIAS.txt`. |

### Escenarios de Captura

| Escenario | Implementación | Ventaja |
| :--- | :--- | :--- |
| **Borderless Windowed y Anti-Cheat (por defecto)** | ETW + ventana overlay nativa transparente (`Direct2D` + `DirectWrite`) | No inyecta DLLs en juegos. Se oculta automáticamente en el escritorio si `Solo en juegos` está activo. |
| **Fullscreen Exclusivo antiguo (*opt-in*)** | `sansihud_hook.dll` con hook DX11 + memoria compartida IPC | Reutiliza el *framebuffer* pre-renderizado del daemon y bloquea procesos protegidos. |

## 🌐 Endpoints del Servidor Local (`127.0.0.1:4848`)

| Método | Ruta | Descripción |
| :--- | :--- | :--- |
| `GET` | `/` | Editor visual de escenas y configuración. |
| `GET` | `/obs` | Vista transparente (*Browser Source*) para OBS Studio. |
| `GET` | `/ws` | Canal WebSocket bidireccional (estado inicial, telemetría en vivo, cambios de escena y sistema). |
| `GET` | `/api/state` | Devuelve `{ config, telemetry, system, builtin_preset_ids }`. |
| `PUT` | `/api/config` | Reemplaza y persiste la configuración (`AppConfig`). |
| `POST` | `/api/scenes/:id/activate` | Activa una escena por `id`. |
| `POST` | `/api/overlay/toggle` | Muestra/oculta el overlay (`{ "visible": true \| false }` opcional). |
| `GET` | `/api/processes` | Lista procesos de usuario con indicador de bloqueo Anti-Cheat. |
| `POST` | `/api/hook/attach` | Adjunta el hook DX11 *opt-in* al proceso `{ "pid": <PID> }`. |
| `POST` | `/api/system/autostart` | Activa/desactiva el inicio con Windows (`{ "enabled": true \| false }`). |
| `POST` | `/api/system/relaunch-admin` | Solicita relanzamiento elevado mediante UAC. |

## 🚀 Compilación y Ejecución

### Prerrequisitos
- Windows 10/11 (x64).
- Toolchain de **Rust** (edición 2021).
- Opcional para temperatura nativa de CPU: **PawnIO** (`winget install namazso.PawnIO`).

```powershell
# Compilar todo el workspace en release (sansihud.exe, sansihud_hook.dll y copia modules/)
cargo build --release --workspace

# Ejecutar en modo normal y abrir el editor en el navegador
cargo run --release -p monitor-app -- --open

# Probar el diseño de escenas sin lanzar un juego (telemetría simulada)
cargo run -p monitor-app -- --simulate --open
```

### Opciones de línea de comandos (`sansihud.exe`)
- `--open`: abre el editor web en el navegador al iniciar.
- `--port <PUERTO>`: puerto HTTP/WS local (por defecto `4848`).
- `--config <RUTA>`: ruta alternativa para el archivo JSON de configuración (por defecto `%LOCALAPPDATA%\SansiHUD\config.json`).
- `--simulate`: genera telemetría simulada para diseñar escenas sin juego.
- `--headless`: ejecuta solo el servidor web y telemetría (sin overlay Win32 ni bandeja).
- `--attach-pid <PID>`: intenta cargar el hook DX11 *opt-in* en un proceso específico.
- `--version`, `-V`: muestra la versión.

## 🧪 Testing

```powershell
# Ejecutar los 32 tests unitarios/integración del workspace
cargo test --workspace
```

Los tests cubren: validación Anti-Cheat y formateo de argumentos (`monitor-app`), geometría de anclajes/colores/presets/sanitización (`monitor-core`), renderizado Direct2D y ventana *layered* (`monitor-overlay`), cálculo de FPS/percentiles, protección contra *wraparound* QPC y conservación de *peers* ETW, filtro IPv4, sonda ICMP/red, decodificación PawnIO, límites de HWiNFO SHM, filtros/sensores/monitores (`monitor-telemetry`), y endpoints/comandos WebSocket (`monitor-web`).

## 📦 Empaquetar y Compartir

```powershell
# Compila en release, ejecuta tests, verifica dependencias Win32 y genera:
# - dist\SansiHUD-Setup-v1.0.0.exe (instalador Inno Setup 6)
# - dist\SansiHUD-v1.0.0-Windows-x64.zip (paquete portátil)
# - dist\SHA256SUMS.txt
.\scripts\package.ps1
```

- **Instalador gráfico (`.exe`):** `SansiHUD-Setup-v1.0.0.exe` (generado desde [packaging/SansiHUD.iss](packaging/SansiHUD.iss)) instala en `C:\Program Files\SansiHUD`, muestra licencias (`MIT` + `LGPL-2.1-or-later` + aviso de driver externo PawnIO), permite elegir inicio automático con Windows, instala PawnIO si falta (con aviso si falla `winget` o no hay red), mantiene `sansihud_hook.dll` como **componente opcional desmarcado por defecto** para reducir falsos positivos de antivirus y soporta actualizaciones limpias (`AppId` fijo) y desinstalación completa.
- **Paquete portátil (`.zip`):** incluye `Instalar_SansiHUD.bat`, `Desinstalar_SansiHUD.bat`, `LEEME.txt`, `LICENSE`, `LICENCIAS.txt`, `modules/` y `SHA256SUMS.txt`.
- **Logs y diagnóstico:** en ejecución GUI los registros rotativos se guardan en `%LOCALAPPDATA%\SansiHUD\logs\sansihud.log` (máx. 3 archivos × 2 MB), incluyendo cualquier pánico o error crítico de arranque.
- **Seguridad del servidor local:** `http://127.0.0.1:4848` valida las cabeceras `Host`, `Origin` y `Sec-Fetch-Site` para bloquear *DNS rebinding*, CSRF y *Cross-Site WebSocket Hijacking* (CSWSH).
- **Limitaciones de compatibilidad:** el hook opcional `sansihud_hook.dll` es exclusivamente **DX11 x64** (no soporta juegos de 32 bits/x86 ni DX12/Vulkan/OpenGL en *Fullscreen Exclusivo*).
- **Nota sobre SmartScreen:** al no contar aún con firma digital comercial, Windows SmartScreen puede mostrar una advertencia al ejecutar por primera vez (`Más información → Ejecutar de todas formas`).

## 🔐 Permisos (ETW, Kernel-Network y PawnIO)

- **Temperatura nativa de CPU (PawnIO):** requiere tener **PawnIO** instalado, mantener la carpeta `modules/` junto a `sansihud.exe` y ejecutar como Administrador.
- **FPS reales vía ETW (`DXGI` / `D3D9`):** requiere ejecutar `sansihud.exe` como Administrador **o** añadir tu usuario una vez al grupo *Performance Log Users* (SID `S-1-5-32-559`) desde PowerShell como Administrador y cerrar/abrir sesión:

```powershell
Add-LocalGroupMember -SID "S-1-5-32-559" -Member "$env:USERNAME"
```

- **Tráfico de red por PID (`Kernel-Network` ETW):** requiere privilegios elevados; si no están disponibles, `network.rs` continúa funcionando con la tabla TCP (`GetExtendedTcpTable`), sonda ICMP y contadores de interfaz.

## ⌨️ Inicio Automático y Atajos

- **Inicio automático:** activable desde el editor web, el menú de la bandeja del sistema (`Iniciar al iniciar sesión en Windows`), el instalador `.exe` o `Instalar_SansiHUD.bat`. Con permisos elevados crea la tarea `SansiHUD_Autostart`; como usuario estándar usa `HKCU\Software\Microsoft\Windows\CurrentVersion\Run`.
- **Atajos configurables:** por defecto `F9` (mostrar/ocultar overlay) y `F10` (cambiar entre escenas guardadas). Editables en vivo desde *Ajustes avanzados* (`F1–F12`, letras/números, `Insert`, `Home`, `End`, `Delete`, `PageUp`/`PageDown`, `Space` y modificadores `Ctrl`/`Alt`/`Shift`).
- **Bandeja del sistema:** doble clic abre el editor web local; clic derecho abre el menú rápido.

## 📄 Licencia

El código de SansiHUD está bajo licencia **MIT** (ver [LICENSE](LICENSE)) y sus dependencias Rust de `Cargo.lock` usan únicamente licencias permisivas (`MIT`, `Apache-2.0`, `BSD-2-Clause`, `BSD-3-Clause`, `BSL-1.0`, `Unlicense`, `Unicode-3.0`). Los módulos binarios externos en `modules/` (`IntelMSR.bin`, `AMDFamily17.bin`) pertenecen a **PawnIO.Modules** bajo licencia **LGPL-2.1-or-later** (ver [modules/COPYING](modules/COPYING)). El driver opcional **PawnIO** no se redistribuye con SansiHUD y se instala externamente bajo su propia licencia (**GPL-2.0-or-later** con excepciones del autor). Ver detalle completo en [packaging/LICENCIAS.txt](packaging/LICENCIAS.txt).
