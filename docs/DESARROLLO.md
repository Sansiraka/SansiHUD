# Guía de Desarrollo y Arquitectura — SansiHUD

Documentación técnica orientada a personas que desean compilar, probar, empaquetar o contribuir a **SansiHUD**. Para la guía de uso e instalación para usuarios finales, consulta [README.md](../README.md).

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

### Escenarios de Captura y Fuentes de Sensores

| Escenario | Implementación | Ventaja |
| :--- | :--- | :--- |
| **Borderless Windowed y Anti-Cheat (por defecto)** | ETW (`Microsoft-Windows-DXGI` y `Microsoft-Windows-D3D9`) + ventana overlay nativa transparente (`Direct2D` + `DirectWrite`) | No inyecta DLLs en juegos. Se oculta automáticamente en el escritorio si `Solo en juegos` está activo. |
| **Fullscreen Exclusivo antiguo (*opt-in*)** | `sansihud_hook.dll` con hook DX11 + memoria compartida IPC | Reutiliza el *framebuffer* pre-renderizado del daemon y bloquea procesos protegidos conocidos. |

- **Sensores sin WMI:** CPU (`%`, `MHz`) y RAM vía Win32, presupuesto de VRAM vía `DXGI`, uso/VRAM vía `PDH`, métricas de GPU vía **AMD ADL2** (`atiadlxx.dll`) y **NVIDIA NVML** (`nvml.dll`), temperatura nativa de CPU mediante el driver firmado **PawnIO** (`modules/IntelMSR.bin`, `modules/AMDFamily17.bin`) y respaldo opcional a **HWiNFO Shared Memory** o **LibreHardwareMonitor HTTP** (`127.0.0.1:8085/data.json`).
- **Telemetría de red:** seguimiento por PID de conexiones públicas vía **ETW `Microsoft-Windows-Kernel-Network`** (IPv4) y tabla TCP (`GetExtendedTcpTable`), sonda **ICMP** (`IcmpSendEcho`) priorizando el servidor del juego con respaldo a `1.1.1.1` / `8.8.8.8`, estimación de pérdida por retransmisiones TCP y velocidad de bajada/subida (`Mbps`) vía `GetIfEntry2` / `GetIfTable2`.
- **Detección adaptativa de pantalla completa y API gráfica:** `sensors.rs` consulta `SHQueryUserNotificationState` (`QUNS_RUNNING_D3D_FULL_SCREEN`) junto con `IsWow64Process` y `TH32CS_SNAPMODULE` (omitido en procesos Anti-Cheat) para informar `display_mode`, `graphics_api`, `hook_active` y `target_is_wow64`. En modo *opt-in* (`auto_hook_mode`: `whitelist_only` o `safe_dx11_fse`), adjunta `sansihud_hook.dll` una vez por PID en juegos DX11 x64 sin Anti-Cheat y pausa la ventana Win32 (`ipc_only`) mientras el hook dibuja por IPC.
- **Endpoints y WebSocket:** `SetAutoHook { mode, games }` actualiza la adaptación automática y sanitiza entradas excluidas o asociadas a Anti-Cheat.

## 🌐 Endpoints del Servidor Local (`127.0.0.1:4848`)

El servidor local valida las cabeceras `Host`, `Origin` y `Sec-Fetch-Site` para bloquear *DNS rebinding*, CSRF y *Cross-Site WebSocket Hijacking* (CSWSH).

| Método | Ruta | Descripción |
| :--- | :--- | :--- |
| `GET` | `/` | Editor visual de escenas y configuración. |
| `GET` | `/obs` | Vista transparente (*Browser Source*) para OBS Studio. |
| `GET` | `/ws` | Canal WebSocket bidireccional (estado inicial, telemetría en vivo, cambios de escena y sistema). |
| `GET` | `/api/state` | Devuelve `{ config, telemetry, system, builtin_preset_ids }`. |
| `PUT` | `/api/config` | Reemplaza y persiste la configuración (`AppConfig`). |
| `POST` | `/api/scenes/:id/activate` | Activa una escena por `id`. |
| `POST` | `/api/overlay/toggle` | Muestra/oculta el overlay (`{ "visible": true \| false }` opcional). |
| `GET` | `/api/processes` | Lista aplicaciones y procesos activos (`Nombre`, `.exe`, ventana activa e indicador de bloqueo Anti-Cheat). |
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
- `--help`, `-h`: muestra la ayuda de uso.

## 🧪 Testing

```powershell
# Ejecutar los 37 tests unitarios/integración del workspace
cargo test --workspace
```

Los tests cubren: validación Anti-Cheat y formateo de argumentos (`monitor-app`), geometría de anclajes/colores/presets/sanitización (`monitor-core`), renderizado Direct2D y ventana *layered* (`monitor-overlay`), cálculo de FPS/percentiles, protección contra *wraparound* QPC y conservación de *peers* ETW, filtro IPv4, sonda ICMP/red, decodificación PawnIO, límites de HWiNFO SHM, filtros/sensores/monitores (`monitor-telemetry`), y endpoints/comandos WebSocket (`monitor-web`).

## 📦 Empaquetado de Releases

```powershell
# Compila en release, ejecuta tests, verifica dependencias Win32 y genera:
# - dist\SansiHUD-Setup-v1.2.0.exe (instalador Inno Setup 6)
# - dist\SansiHUD-v1.2.0-Windows-x64.zip (paquete portátil)
# - dist\SHA256SUMS.txt
.\scripts\package.ps1
```

- **Instalador gráfico (`.exe`):** generado desde [packaging/SansiHUD.iss](../packaging/SansiHUD.iss). Instala en `C:\Program Files\SansiHUD`, muestra licencias (`MIT` + `LGPL-2.1-or-later` + aviso de driver externo PawnIO), ofrece inicio automático con Windows, instala PawnIO si falta (con aviso si falla `winget` o no hay red), mantiene `sansihud_hook.dll` desmarcado por defecto y soporta actualizaciones limpias (`AppId` fijo) y desinstalación completa.
- **Paquete portátil (`.zip`):** incluye `Instalar_SansiHUD.bat`, `Desinstalar_SansiHUD.bat`, `LEEME.txt`, `LICENSE`, `LICENCIAS.txt`, `modules/` y `SHA256SUMS.txt`.
- **Logs y diagnóstico:** `%LOCALAPPDATA%\SansiHUD\logs\sansihud.log` (rotativos: máx. 3 archivos × 2 MB), incluyendo cualquier pánico o error crítico de arranque.

## 🔐 Permisos Técnicos (ETW, Kernel-Network y PawnIO)

- **FPS reales vía ETW (`DXGI` / `D3D9`):** requiere ejecutar `sansihud.exe` como Administrador **o** añadir tu usuario una vez al grupo *Performance Log Users* (SID `S-1-5-32-559`) desde PowerShell como Administrador y volver a iniciar sesión:

```powershell
Add-LocalGroupMember -SID "S-1-5-32-559" -Member "$env:USERNAME"
```

- **Temperatura nativa de CPU (PawnIO):** requiere **PawnIO** instalado, la carpeta `modules/` junto a `sansihud.exe` y ejecución como Administrador.
- **Tráfico de red por PID (`Kernel-Network` ETW):** requiere privilegios elevados; sin ellos, `network.rs` continúa operando mediante `GetExtendedTcpTable`, sonda ICMP y contadores de interfaz (`GetIfEntry2` / `GetIfTable2`).
- **Inicio automático:** con privilegios elevados crea la tarea programada `SansiHUD_Autostart` (`/RL HIGHEST`); como usuario estándar usa `HKCU\Software\Microsoft\Windows\CurrentVersion\Run`.

## ⚠️ Limitaciones del Hook DX11 Opcional

- `sansihud_hook.dll` es exclusivamente **DX11 x64**. No soporta juegos de 32 bits (x86) ni DX12, Vulkan u OpenGL en *Fullscreen Exclusivo*.
- Bloquea por nombre los procesos asociados a sistemas Anti-Cheat conocidos.

## 📄 Licencias

Ver [LICENSE](../LICENSE), [modules/COPYING](../modules/COPYING) y [packaging/LICENCIAS.txt](../packaging/LICENCIAS.txt).
