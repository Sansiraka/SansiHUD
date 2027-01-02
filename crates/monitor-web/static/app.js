(() => {
  const METRIC_DEFAULTS = {
    fps: { name: "FPS", label: "FPS", unit: "fps", width: 70, height: 22, font_size: 16, color: "#FACC15FF", precision: 0, show_label: false },
    frametime_ms: { name: "Frametime", label: "FT", unit: "ms", width: 88, height: 22, font_size: 14, color: "#F4F4F5FF", precision: 1, show_label: true },
    one_percent_low: { name: "1% Low", label: "1% LOW", unit: "fps", width: 108, height: 22, font_size: 14, color: "#93C5FDFF", precision: 0, show_label: true },
    zero_one_percent_low: { name: "0.1% Low", label: "0.1% LOW", unit: "fps", width: 120, height: 22, font_size: 14, color: "#93C5FDFF", precision: 0, show_label: true },
    frametime_graph: { name: "Gráfica Frametime", label: "FT", unit: "ms", width: 170, height: 26, font_size: 11, color: "#93C5FDFF", precision: 1, show_label: false },
    gpu_usage: { name: "Uso GPU", label: "GPU", unit: "%", width: 76, height: 22, font_size: 15, color: "#4ADE80FF", precision: 0, show_label: true },
    gpu_temp: { name: "Temp GPU", label: "GPU", unit: "°C", width: 52, height: 22, font_size: 15, color: "#F4F4F5FF", precision: 0, show_label: false },
    gpu_hotspot_temp: { name: "Hotspot GPU", label: "HS", unit: "°C", width: 70, height: 22, font_size: 14, color: "#FB923CFF", precision: 0, show_label: true },
    gpu_power_watts: { name: "Consumo GPU", label: "PWR", unit: "W", width: 80, height: 22, font_size: 14, color: "#F4F4F5FF", precision: 0, show_label: true },
    gpu_clock_mhz: { name: "Reloj GPU", label: "CLK", unit: "MHz", width: 96, height: 22, font_size: 14, color: "#F4F4F5FF", precision: 0, show_label: true },
    vram_used_gb: { name: "VRAM (GB)", label: "VRAM", unit: "GB", width: 92, height: 22, font_size: 15, color: "#F472B6FF", precision: 1, show_label: true },
    vram_used_mb: { name: "VRAM (MB)", label: "VRAM", unit: "MB", width: 108, height: 22, font_size: 14, color: "#F472B6FF", precision: 0, show_label: true },
    cpu_usage: { name: "Uso CPU", label: "CPU", unit: "%", width: 76, height: 22, font_size: 15, color: "#FB923CFF", precision: 0, show_label: true },
    cpu_temp: { name: "Temp CPU", label: "CPU", unit: "°C", width: 52, height: 22, font_size: 15, color: "#F4F4F5FF", precision: 0, show_label: false },
    cpu_clock_mhz: { name: "Reloj CPU", label: "CPU", unit: "MHz", width: 96, height: 22, font_size: 14, color: "#F4F4F5FF", precision: 0, show_label: true },
    ram_used_gb: { name: "RAM (GB)", label: "RAM", unit: "GB", width: 92, height: 22, font_size: 15, color: "#F472B6FF", precision: 1, show_label: true },
    ram_used_mb: { name: "RAM (MB)", label: "RAM", unit: "MB", width: 108, height: 22, font_size: 14, color: "#F472B6FF", precision: 0, show_label: true },
    net_latency_ms: { name: "Latencia Red", label: "PING", unit: "ms", width: 92, height: 22, font_size: 15, color: "#38BDF8FF", precision: 0, show_label: true },
    net_packet_loss: { name: "Pérdida Paquetes", label: "LOSS", unit: "%", width: 86, height: 22, font_size: 15, color: "#4ADE80FF", precision: 0, show_label: true },
    net_download_mbps: { name: "Red Bajada", label: "↓", unit: "Mbps", width: 104, height: 22, font_size: 15, color: "#93C5FDFF", precision: 1, show_label: true },
    net_upload_mbps: { name: "Red Subida", label: "↑", unit: "Mbps", width: 100, height: 22, font_size: 15, color: "#C4B5FDFF", precision: 1, show_label: true },
    target_app: { name: "Juego activo", label: "APP", unit: "", width: 150, height: 22, font_size: 13, color: "#93C5FDFF", precision: 0, show_label: false },
    custom_label: { name: "Texto fijo", label: "RAM", unit: "", width: 48, height: 22, font_size: 15, color: "#93C5FDFF", precision: 0, show_label: false },
    separator: { name: "Separador |", label: "|", unit: "", width: 12, height: 22, font_size: 14, color: "#94A3B899", precision: 0, show_label: false },
  };

  const HIGHER_IS_BETTER = new Set(["fps", "one_percent_low", "zero_one_percent_low"]);

  let appConfig = null;
  let appVersion = "";
  let cachedProcesses = [];
  let telemetry = null;
  let systemStatus = null;
  let builtinPresetIds = new Set(["barra-inline", "esports", "esports-minimal", "full-telemetry", "top-bar"]);
  let selectedWidgetId = null;
  let ws = null;
  let sendTimer = null;
  let stageScale = 0.5;
  let stageMonitorW = 1920;
  let stageMonitorH = 1080;
  let hudMagnify = false;

  const $ = (id) => document.getElementById(id);

  const elConn = $("conn-badge");
  const elGameBadge = $("game-badge");
  const elSceneSelect = $("scene-select");
  const elBtnDeleteScene = $("btn-delete-scene");
  const elTargetMonitor = $("target-monitor-select");
  const elCanvasResSelect = $("canvas-res-select");
  const elBtnOnlyGames = $("btn-only-games");
  const elBtnToggle = $("btn-toggle-overlay");
  const elCaptureMode = $("capture-mode");
  const elCustomGames = $("custom-games-input");
  const elStageViewport = $("stage-viewport");
  const elMonitorStage = $("monitor-stage");
  const elHudFrame = $("hud-frame");
  const elHudLayer = $("hud-widgets-layer");
  const elHudResize = $("hud-resize-handle");
  const elSnapX = $("snap-guide-x");
  const elSnapY = $("snap-guide-y");
  const elCoords = $("canvas-coords");
  const elWidgetList = $("widget-list");
  const elItemCount = $("item-count-badge");
  const elLiveStatus = $("live-status");
  const elWidgetEmpty = $("widget-empty");
  const elWidgetForm = $("widget-form");
  const elSceneForm = $("scene-form");
  const advDialog = $("advanced-dialog");

  function isBuiltinPreset(id) {
    return builtinPresetIds.has(id);
  }

  function activeScene() {
    if (!appConfig || !Array.isArray(appConfig.scenes)) return null;
    return appConfig.scenes.find((s) => s.id === appConfig.active_scene_id) || appConfig.scenes[0];
  }

  function clamp(val, min, max) {
    return Math.max(min, Math.min(max, val));
  }

  function hexToCss(hex) {
    if (!hex) return "transparent";
    const h = hex.replace("#", "");
    if (h.length === 8) {
      const r = parseInt(h.slice(0, 2), 16);
      const g = parseInt(h.slice(2, 4), 16);
      const b = parseInt(h.slice(4, 6), 16);
      const a = parseInt(h.slice(6, 8), 16) / 255;
      return `rgba(${r}, ${g}, ${b}, ${a.toFixed(3)})`;
    }
    return `#${h.slice(0, 6)}`;
  }

  function hex6(hex) {
    const h = (hex || "#FFFFFF").replace("#", "");
    return "#" + h.slice(0, 6).padEnd(6, "F");
  }

  function alphaPctFromHex(hex) {
    const h = (hex || "#00000000").replace("#", "");
    if (h.length !== 8) return 100;
    return Math.round((parseInt(h.slice(6, 8), 16) / 255) * 100);
  }

  function combineHexAlpha(hexRgb, alphaPct) {
    const rgb = hex6(hexRgb).slice(1);
    const a = Math.round((clamp(alphaPct, 0, 100) / 100) * 255)
      .toString(16)
      .padStart(2, "0")
      .toUpperCase();
    return `#${rgb}${a}`;
  }

  function announce(msg) {
    elLiveStatus.textContent = msg;
  }

  function resolveMonitorDimensions() {
    const desktopW = telemetry?.monitor_width || window.screen.width || 1920;
    const desktopH = telemetry?.monitor_height || window.screen.height || 1080;

    const autoOpt = elCanvasResSelect.querySelector('option[value="auto"]');
    if (autoOpt) {
      autoOpt.textContent = `Escritorio real (${desktopW} × ${desktopH})`;
    }

    const chosen = elCanvasResSelect.value;
    if (chosen && chosen !== "auto" && chosen.includes("x")) {
      const [wStr, hStr] = chosen.split("x");
      const w = parseInt(wStr, 10);
      const h = parseInt(hStr, 10);
      if (w > 0 && h > 0) {
        return { width: w, height: h };
      }
    }
    return { width: desktopW, height: desktopH };
  }

  function computeHudScreenPos(sc, monitorW, monitorH) {
    const maxX = Math.max(0, monitorW - sc.width);
    const maxY = Math.max(0, monitorH - sc.height);
    let x = sc.offset_x;
    let y = sc.offset_y;

    switch (sc.anchor) {
      case "top_right":
        x = monitorW - sc.width - sc.offset_x;
        y = sc.offset_y;
        break;
      case "bottom_left":
        x = sc.offset_x;
        y = monitorH - sc.height - sc.offset_y;
        break;
      case "bottom_right":
        x = monitorW - sc.width - sc.offset_x;
        y = monitorH - sc.height - sc.offset_y;
        break;
      case "top_left":
      case "custom":
      default:
        break;
    }

    return {
      x: Math.round(clamp(x, 0, maxX)),
      y: Math.round(clamp(y, 0, maxY)),
      maxX,
      maxY,
    };
  }

  function anchorLabel(anchor) {
    switch (anchor) {
      case "top_left": return "Sup. Izq.";
      case "top_right": return "Sup. Der.";
      case "bottom_left": return "Inf. Izq.";
      case "bottom_right": return "Inf. Der.";
      case "custom":
      default:
        return "Libre";
    }
  }

  function sendWs(payload) {
    if (ws && ws.readyState === WebSocket.OPEN) {
      ws.send(JSON.stringify(payload));
    }
  }

  function scheduleSyncScene() {
    clearTimeout(sendTimer);
    sendTimer = setTimeout(() => {
      const sc = activeScene();
      if (sc) {
        sendWs({ type: "update_scene", scene: sc });
      }
    }, 65);
  }

  function extractMetricValue(metric) {
    if (!telemetry) return null;
    switch (metric) {
      case "fps": return telemetry.fps > 0 ? telemetry.fps : null;
      case "frametime_ms": return telemetry.frametime_ms > 0 ? telemetry.frametime_ms : null;
      case "one_percent_low": return telemetry.fps_1_low > 0 ? telemetry.fps_1_low : null;
      case "zero_one_percent_low": return telemetry.fps_0_1_low > 0 ? telemetry.fps_0_1_low : null;
      case "gpu_usage": return telemetry.gpu_usage_pct;
      case "gpu_temp": return telemetry.gpu_temp_c;
      case "gpu_hotspot_temp": return telemetry.gpu_hotspot_c;
      case "gpu_power_watts": return telemetry.gpu_power_w;
      case "gpu_clock_mhz": return telemetry.gpu_clock_mhz;
      case "vram_used_mb": return telemetry.vram_used_mb;
      case "vram_used_gb": return telemetry.vram_used_mb != null ? telemetry.vram_used_mb / 1024 : null;
      case "cpu_usage": return telemetry.cpu_usage_pct;
      case "cpu_temp": return telemetry.cpu_temp_c;
      case "cpu_clock_mhz": return telemetry.cpu_clock_mhz;
      case "ram_used_mb": return telemetry.ram_used_mb;
      case "ram_used_gb": return telemetry.ram_used_mb != null ? telemetry.ram_used_mb / 1024 : null;
      case "net_latency_ms": return telemetry.net_latency_ms;
      case "net_packet_loss": return telemetry.net_packet_loss_pct;
      case "net_download_mbps": return telemetry.net_download_mbps;
      case "net_upload_mbps": return telemetry.net_upload_mbps;
      default: return null;
    }
  }

  function resolveWidgetColor(w, val) {
    if (val == null || Number.isNaN(val)) return w.color;
    const higherBetter = HIGHER_IS_BETTER.has(w.metric);
    if (w.critical_threshold != null) {
      const hit = higherBetter ? val <= w.critical_threshold : val >= w.critical_threshold;
      if (hit) return w.critical_color || "#EF4444FF";
    }
    if (w.warning_threshold != null) {
      const hit = higherBetter ? val <= w.warning_threshold : val >= w.warning_threshold;
      if (hit) return w.warning_color || "#FBBF24FF";
    }
    return w.color;
  }

  function formatWidgetText(w) {
    if (w.metric === "separator") return w.label || "|";
    if (w.metric === "custom_label") return w.label || "HUD";
    if (w.metric === "target_app") {
      const appName = telemetry?.active_process || "Juego.exe";
      const sep = w.show_colon ? ": " : " ";
      return w.show_label ? `${w.label || "APP"}${sep}${appName}` : appName;
    }
    if (w.metric === "frametime_graph") return "";

    const val = extractMetricValue(w.metric);
    const meta = METRIC_DEFAULTS[w.metric] || { unit: "" };
    const numStr = val == null ? "--" : Number(val).toFixed(w.precision ?? 0);
    const unitStr = w.show_unit && meta.unit ? ` ${meta.unit}` : "";

    if (w.show_label && w.label) {
      const sep = w.show_colon ? ": " : " ";
      return `${w.label}${sep}${numStr}${unitStr}`;
    }
    return `${numStr}${unitStr}`;
  }

  function metricProgressPct(w, val) {
    if (val == null) return 0;
    if (w.metric.includes("usage")) return clamp(val, 0, 100);
    if (w.metric.includes("temp")) return clamp((val / 105) * 100, 0, 100);
    if (w.metric === "fps" || w.metric === "one_percent_low" || w.metric === "zero_one_percent_low") {
      return clamp((val / 240) * 100, 0, 100);
    }
    if (w.metric === "ram_used_mb") {
      const totalMb = telemetry?.ram_total_mb || 32768;
      return clamp((val / totalMb) * 100, 0, 100);
    }
    if (w.metric === "ram_used_gb") {
      const totalGb = (telemetry?.ram_total_mb || 32768) / 1024;
      return clamp((val / totalGb) * 100, 0, 100);
    }
    if (w.metric === "vram_used_mb") {
      const budgetMb = telemetry?.vram_budget_mb || 8192;
      return clamp((val / budgetMb) * 100, 0, 100);
    }
    if (w.metric === "vram_used_gb") {
      const budgetGb = (telemetry?.vram_budget_mb || 8192) / 1024;
      return clamp((val / budgetGb) * 100, 0, 100);
    }
    if (w.metric === "net_latency_ms") return clamp((val / 150) * 100, 0, 100);
    if (w.metric === "net_packet_loss") return clamp((val / 20) * 100, 0, 100);
    if (w.metric === "net_download_mbps") return clamp((val / 100) * 100, 0, 100);
    if (w.metric === "net_upload_mbps") return clamp((val / 50) * 100, 0, 100);
    return clamp(val, 0, 100);
  }

  function autoAlignRow(sc, syncNow) {
    if (!sc) return;
    let cursorX = 8;
    for (const w of sc.widgets) {
      if (!w.visible) continue;
      w.x = cursorX;
      w.y = 4;
      const estimated = Math.max(
        w.metric === "separator" ? 10 : 28,
        Math.round(w.width)
      );
      w.width = estimated;
      w.height = Math.max(20, Math.round(w.height));
      cursorX += estimated + (w.metric === "separator" ? 5 : 7);
    }
    sc.width = clamp(cursorX + 4, 120, 1440);
    sc.height = clamp(Math.max(30, sc.height), 24, 600);
    renderSceneForm();
    renderCanvas();
    if (syncNow) scheduleSyncScene();
  }

  function layoutMonitorStage() {
    const dims = resolveMonitorDimensions();
    stageMonitorW = dims.width;
    stageMonitorH = dims.height;

    const rect = elStageViewport.getBoundingClientRect();
    if (rect.width < 40 || rect.height < 40) return;

    const padX = rect.width < 500 ? 22 : 58;
    const padY = rect.height < 300 ? 22 : 48;
    const maxW = Math.max(160, rect.width - padX);
    const maxH = Math.max(110, rect.height - padY);
    const aspect = stageMonitorW / stageMonitorH;

    let stageW = maxW;
    let stageH = stageW / aspect;
    if (stageH > maxH) {
      stageH = maxH;
      stageW = stageH * aspect;
    }

    elMonitorStage.style.width = `${Math.round(stageW)}px`;
    elMonitorStage.style.height = `${Math.round(stageH)}px`;
    stageScale = stageW / stageMonitorW;

    positionHudFrame();
  }

  function positionHudFrame() {
    const sc = activeScene();
    if (!sc) return;
    const pos = computeHudScreenPos(sc, stageMonitorW, stageMonitorH);

    elHudFrame.style.left = `${(pos.x * stageScale).toFixed(2)}px`;
    elHudFrame.style.top = `${(pos.y * stageScale).toFixed(2)}px`;
    elHudFrame.style.width = `${Math.max(18, sc.width * stageScale).toFixed(2)}px`;
    elHudFrame.style.height = `${Math.max(10, sc.height * stageScale).toFixed(2)}px`;

    const zoomFactor = hudMagnify ? Math.max(1.0, 1.7) : 1.0;
    const originX = pos.x + sc.width / 2 > stageMonitorW / 2 ? "right" : "left";
    const originY = pos.y + sc.height / 2 > stageMonitorH / 2 ? "bottom" : "top";
    elHudFrame.style.transformOrigin = `${originX} ${originY}`;
    elHudFrame.style.transform = hudMagnify ? `scale(${zoomFactor})` : "";

    elHudLayer.style.width = `${sc.width}px`;
    elHudLayer.style.height = `${sc.height}px`;
    elHudLayer.style.transform = `scale(${stageScale.toFixed(6)})`;

    elCoords.textContent = `Monitor ${stageMonitorW}×${stageMonitorH} · HUD X: ${pos.x} Y: ${pos.y} (${sc.width}×${sc.height})`;

    $("sc-ox").max = String(pos.maxX);
    $("sc-oy").max = String(pos.maxY);
    if (document.activeElement !== $("sc-ox")) $("sc-ox").value = pos.x;
    if (document.activeElement !== $("sc-oy")) $("sc-oy").value = pos.y;
    $("anchor-mode-label").textContent = anchorLabel(sc.anchor);
    updatePresetButtonHighlight(sc, pos);
  }

  function updatePresetButtonHighlight(sc, pos) {
    const cx = Math.round((stageMonitorW - sc.width) / 2);
    const cy = Math.round((stageMonitorH - sc.height) / 2);

    document.querySelectorAll(".pos-btn[data-pos]").forEach((btn) => {
      const p = btn.dataset.pos;
      let match = false;
      if (p === sc.anchor) match = true;
      if (sc.anchor === "custom") {
        if (p === "center" && Math.abs(pos.x - cx) <= 2 && Math.abs(pos.y - cy) <= 2) match = true;
        if (p === "top_center" && Math.abs(pos.x - cx) <= 2 && pos.y <= 20) match = true;
        if (p === "bottom_center" && Math.abs(pos.x - cx) <= 2 && pos.y >= Math.max(0, stageMonitorH - sc.height - 20)) match = true;
      }
      btn.classList.toggle("active", match);
    });
  }

  function renderTopbar() {
    if (!appConfig) return;
    elSceneSelect.innerHTML = "";
    for (const s of appConfig.scenes) {
      const opt = document.createElement("option");
      opt.value = s.id;
      opt.textContent = s.name;
      if (s.id === appConfig.active_scene_id) opt.selected = true;
      elSceneSelect.appendChild(opt);
    }

    if (elBtnDeleteScene) {
      const cur = activeScene();
      const isPreset = cur ? isBuiltinPreset(cur.id) : false;
      elBtnDeleteScene.disabled = !cur || appConfig.scenes.length <= 1 || isPreset;
      elBtnDeleteScene.title = isPreset
        ? "Las plantillas predeterminadas no se pueden eliminar (usa Duplicar para crear una personalizada)"
        : "Eliminar escena actual";
    }

    syncTargetMonitorOptions();

    elBtnOnlyGames.setAttribute("aria-pressed", String(Boolean(appConfig.only_in_games)));
    elBtnOnlyGames.textContent = appConfig.only_in_games ? "Solo en juegos" : "Siempre visible";

    elBtnToggle.setAttribute("aria-pressed", String(Boolean(appConfig.overlay_visible)));
    elBtnToggle.textContent = appConfig.overlay_visible ? "Overlay activo (F9)" : "Overlay oculto (F9)";

    if (elCaptureMode) elCaptureMode.value = appConfig.capture_mode || "auto_etw_first";
    if (elCustomGames) elCustomGames.value = (appConfig.custom_games || []).join(", ");
    syncAutoHookControls();
  }

  function syncAutoHookControls() {
    if (!appConfig) return;
    const mode = appConfig.auto_hook_mode || "off";
    document.querySelectorAll('input[name="auto_hook_mode"]').forEach((radio) => {
      radio.checked = radio.value === mode;
    });
    const wrap = $("auto-hook-games-wrap");
    if (wrap) wrap.hidden = mode !== "whitelist_only";
    const gamesInput = $("auto-hook-games-input");
    if (gamesInput && document.activeElement !== gamesInput) {
      gamesInput.value = (appConfig.auto_hook_games || []).join(", ");
    }
  }

  function syncTargetMonitorOptions() {
    if (!elTargetMonitor) return;
    const monitors = telemetry?.monitors || [];
    const curVal = appConfig?.target_monitor || "auto";
    const signature = monitors.map((m) => `${m.index}:${m.width}x${m.height}`).join("|");
    if (elTargetMonitor.dataset.sig !== signature) {
      elTargetMonitor.innerHTML = "";
      const optAuto = document.createElement("option");
      optAuto.value = "auto";
      optAuto.textContent = "Auto (juego activo)";
      const optPrimary = document.createElement("option");
      optPrimary.value = "primary";
      optPrimary.textContent = "Monitor principal";
      elTargetMonitor.append(optAuto, optPrimary);
      for (const m of monitors) {
        const opt = document.createElement("option");
        opt.value = String(m.index);
        opt.textContent = m.name;
        elTargetMonitor.appendChild(opt);
      }
      elTargetMonitor.dataset.sig = signature;
    }
    elTargetMonitor.value = curVal;
  }

  function renderSceneForm() {
    const sc = activeScene();
    if (!sc) return;
    $("sc-name").value = sc.name;
    $("sc-w").value = sc.width;
    $("sc-h").value = sc.height;
    $("sc-bg-color").value = hex6(sc.background_color);
    const alphaPct = alphaPctFromHex(sc.background_color);
    $("sc-bg-alpha").value = alphaPct;
    $("sc-bg-alpha-val").textContent = `${alphaPct}%`;
    $("sc-font").value = sc.font_family || "Bahnschrift";
    $("sc-hz").value = sc.refresh_hz || 4;
    $("sc-shadow").checked = Boolean(sc.text_shadow);
    positionHudFrame();
  }

  function renderWidgetList() {
    const sc = activeScene();
    elWidgetList.innerHTML = "";
    if (!sc) {
      elItemCount.textContent = "0";
      return;
    }

    if (!selectedWidgetId && sc.widgets.length > 0) {
      selectedWidgetId = sc.widgets[0].id;
    }

    elItemCount.textContent = String(sc.widgets.length);

    for (const w of sc.widgets) {
      const li = document.createElement("li");
      li.className = "scene-item-row";
      if (w.id === selectedWidgetId) li.classList.add("selected");
      if (!w.visible) li.classList.add("hidden-item");
      li.setAttribute("role", "option");
      li.setAttribute("aria-selected", String(w.id === selectedWidgetId));

      const left = document.createElement("div");
      left.className = "item-main";

      const dot = document.createElement("span");
      dot.className = "item-dot";
      dot.style.background = hex6(w.color);

      const meta = METRIC_DEFAULTS[w.metric];
      const name = document.createElement("span");
      name.className = "item-name";
      name.textContent = w.label ? `${meta?.name || w.metric} (${w.label})` : (meta?.name || w.metric);

      left.append(dot, name);

      const live = document.createElement("span");
      live.className = "item-live";
      live.dataset.layerValId = w.id;
      live.textContent = w.visible ? formatWidgetText(w) : "Oculto";

      li.append(left, live);
      li.addEventListener("click", () => {
        selectedWidgetId = w.id;
        renderWidgetList();
        renderWidgetInspector();
        renderCanvas();
      });

      elWidgetList.appendChild(li);
    }
  }

  function renderWidgetInspector() {
    const sc = activeScene();
    const w = sc?.widgets.find((item) => item.id === selectedWidgetId);

    if (!w) {
      elWidgetEmpty.hidden = false;
      elWidgetForm.hidden = true;
      return;
    }

    elWidgetEmpty.hidden = true;
    elWidgetForm.hidden = false;

    const meta = METRIC_DEFAULTS[w.metric];
    $("w-metric-title").textContent = meta?.name || w.metric;
    $("w-label").value = w.label ?? "";
    $("w-color").value = hex6(w.color);
    $("w-accent").value = hex6(w.accent_color || "#93C5FDFF");
    $("w-size").value = Math.round(w.font_size || 15);
    $("w-size-readout").textContent = `${Math.round(w.font_size || 15)} px`;
    $("w-show-label").checked = Boolean(w.show_label);
    $("w-show-unit").checked = Boolean(w.show_unit);
    $("w-show-colon").checked = Boolean(w.show_colon);
    $("w-show-bar").checked = Boolean(w.show_bar);
    $("w-prec").value = w.precision ?? 0;
    $("w-x").value = Math.round(w.x);
    $("w-y").value = Math.round(w.y);
    $("w-w").value = Math.round(w.width);
    $("w-h").value = Math.round(w.height);
    $("w-warn").value = w.warning_threshold ?? "";
    $("w-crit").value = w.critical_threshold ?? "";
  }

  function renderCanvas() {
    const sc = activeScene();
    if (!sc) return;

    elHudLayer.style.background = hexToCss(sc.background_color);
    elHudLayer.style.borderRadius = `${sc.corner_radius || 0}px`;
    elHudLayer.style.border =
      (sc.border_width || 0) > 0
        ? `${sc.border_width}px solid ${hexToCss(sc.border_color)}`
        : "none";
    elHudLayer.style.fontFamily = `"${sc.font_family || "Bahnschrift"}", "Segoe UI", sans-serif`;
    elHudLayer.style.opacity = String(sc.opacity ?? 1);
    elHudLayer.innerHTML = "";

    for (const w of sc.widgets) {
      if (!w.visible) continue;
      const box = document.createElement("div");
      box.className = "hud-widget";
      if (w.id === selectedWidgetId) box.classList.add("selected");
      box.dataset.widgetId = w.id;
      box.style.left = `${w.x}px`;
      box.style.top = `${w.y}px`;
      box.style.width = `${w.width}px`;
      box.style.height = `${w.height}px`;
      box.style.fontSize = `${w.font_size}px`;
      box.style.fontWeight = w.metric === "separator" ? "400" : "700";

      const val = extractMetricValue(w.metric);
      box.style.color = hexToCss(resolveWidgetColor(w, val));
      if (sc.text_shadow) {
        box.style.textShadow = "1px 1px 2px rgba(0, 0, 0, 0.95)";
      }

      if (w.metric === "frametime_graph") {
        const svg = document.createElementNS("http://www.w3.org/2000/svg", "svg");
        svg.setAttribute("viewBox", "0 0 100 30");
        svg.setAttribute("preserveAspectRatio", "none");
        svg.classList.add("hud-graph-svg");
        const poly = document.createElementNS("http://www.w3.org/2000/svg", "polyline");
        poly.setAttribute("fill", "none");
        poly.setAttribute("stroke", hexToCss(w.accent_color || w.color));
        poly.setAttribute("stroke-width", "1.6");
        poly.setAttribute("points", buildFrametimePoints());
        poly.dataset.graphId = w.id;
        svg.appendChild(poly);
        box.appendChild(svg);
      } else {
        const txt = document.createElement("span");
        txt.className = "hud-widget-text";
        txt.dataset.textId = w.id;
        txt.textContent = formatWidgetText(w);
        box.appendChild(txt);

        if (w.show_bar) {
          const track = document.createElement("div");
          track.className = "hud-bar-track";
          const fill = document.createElement("div");
          fill.className = "hud-bar-fill";
          fill.dataset.barId = w.id;
          fill.style.background = hexToCss(w.accent_color || "#93C5FDFF");
          fill.style.width = `${metricProgressPct(w, val).toFixed(1)}%`;
          track.appendChild(fill);
          box.appendChild(track);
        }
      }

      elHudLayer.appendChild(box);
    }

    positionHudFrame();
  }

  function buildFrametimePoints() {
    const arr = telemetry?.frametime_history;
    if (!arr || arr.length < 2) {
      return "0,18 20,16 40,17 60,15 80,18 100,16";
    }
    const sample = arr.slice(-48);
    const maxFt = Math.max(25, ...sample);
    return sample
      .map((ft, idx) => {
        const x = (idx / Math.max(1, sample.length - 1)) * 100;
        const y = 28 - clamp((ft / maxFt) * 26, 0, 26);
        return `${x.toFixed(1)},${y.toFixed(1)}`;
      })
      .join(" ");
  }

  function refreshLiveValuesInPlace() {
    const sc = activeScene();
    if (!sc) return;

    for (const w of sc.widgets) {
      const safeId = CSS.escape(String(w.id));
      if (w.visible) {
        const textEl = elHudLayer.querySelector(`[data-text-id="${safeId}"]`);
        const val = extractMetricValue(w.metric);
        if (textEl) {
          textEl.textContent = formatWidgetText(w);
          const widgetBox = textEl.closest(".hud-widget");
          if (widgetBox) widgetBox.style.color = hexToCss(resolveWidgetColor(w, val));
        }
        const barEl = elHudLayer.querySelector(`[data-bar-id="${safeId}"]`);
        if (barEl) {
          barEl.style.width = `${metricProgressPct(w, val).toFixed(1)}%`;
        }
        const graphEl = elHudLayer.querySelector(`[data-graph-id="${safeId}"]`);
        if (graphEl) {
          graphEl.setAttribute("points", buildFrametimePoints());
        }
      }

      const layerEl = elWidgetList.querySelector(`[data-layer-val-id="${safeId}"]`);
      if (layerEl) {
        layerEl.textContent = w.visible ? formatWidgetText(w) : "Oculto";
      }
    }
  }

  function renderTelemetrySummary() {
    if (!telemetry) return;

    const dims = resolveMonitorDimensions();
    if (dims.width !== stageMonitorW || dims.height !== stageMonitorH) {
      layoutMonitorStage();
    }

    if (telemetry.in_game && telemetry.active_process) {
      const modeNames = {
        exclusive_fullscreen: "Pantalla compl. excl.",
        borderless: "Sin bordes",
        windowed: "Ventana",
      };
      const apiNames = {
        dx9: "DX9",
        dx11: "DX11",
        dx12: "DX12",
        vulkan: "Vulkan",
        open_gl: "OpenGL",
      };
      const modeLabel = modeNames[telemetry.display_mode] || "";
      const apiLabel = apiNames[telemetry.graphics_api] || "";
      const details = [];
      if (apiLabel) details.push(apiLabel);
      if (telemetry.hook_active) details.push("Hook");
      const suffix = modeLabel
        ? ` · ${modeLabel}${details.length ? ` (${details.join(" · ")})` : ""}`
        : (details.length ? ` · ${details.join(" · ")}` : "");
      elGameBadge.textContent = `Juego: ${telemetry.active_process}${suffix}`;
      elGameBadge.className = "pill ok";
    } else {
      elGameBadge.textContent = telemetry.active_process ? `Escritorio (${telemetry.active_process})` : "Sin juego";
      elGameBadge.className = "pill muted";
    }

    $("tel-fps").textContent = telemetry.fps > 0 ? `${telemetry.fps.toFixed(0)} fps` : "—";
    const cpuTemp = telemetry.cpu_temp_c != null ? ` · ${Math.round(telemetry.cpu_temp_c)}°C` : "";
    $("tel-cpu").textContent = telemetry.cpu_usage_pct != null ? `${Math.round(telemetry.cpu_usage_pct)}%${cpuTemp}` : "—";
    const gpuTemp = telemetry.gpu_temp_c != null ? ` · ${Math.round(telemetry.gpu_temp_c)}°C` : "";
    $("tel-gpu").textContent = telemetry.gpu_usage_pct != null ? `${Math.round(telemetry.gpu_usage_pct)}%${gpuTemp}` : "—";
    $("tel-ram").textContent = telemetry.ram_used_mb != null ? `${(telemetry.ram_used_mb / 1024).toFixed(1)} GB` : "—";

    const pingEl = $("tel-ping");
    if (pingEl) {
      const pingText = telemetry.net_latency_ms != null ? `${Math.round(telemetry.net_latency_ms)} ms` : "—";
      const lossText = telemetry.net_packet_loss_pct != null ? ` · ${Math.round(telemetry.net_packet_loss_pct)}%` : "";
      pingEl.textContent = `${pingText}${lossText}`;
      pingEl.title = telemetry.net_target
        ? (telemetry.net_target_is_game ? `Servidor del juego (${telemetry.net_target})` : `Red general (${telemetry.net_target})`)
        : "Sin destino de red";
    }
    const netEl = $("tel-net");
    if (netEl) {
      if (telemetry.net_download_mbps != null || telemetry.net_upload_mbps != null) {
        const dl = telemetry.net_download_mbps != null ? telemetry.net_download_mbps.toFixed(1) : "0.0";
        const ul = telemetry.net_upload_mbps != null ? telemetry.net_upload_mbps.toFixed(1) : "0.0";
        netEl.textContent = `↓${dl} ↑${ul}`;
      } else {
        netEl.textContent = "—";
      }
    }

    const s = telemetry.sensor_sources || {};
    const badges = [
      ["PawnIO", s.pawnio],
      ["HWiNFO", s.hwinfo_shm],
      ["LibreHW", s.librehw_http],
      ["AMD ADL", s.amd_adl],
      ["NVML", s.nvidia_nvml],
      ["ETW", telemetry.etw_status === "active"],
      ["Red", s.net_probe],
    ];

    const wrap = $("sensor-badges");
    wrap.innerHTML = "";
    for (const [label, ok] of badges) {
      const span = document.createElement("span");
      span.className = ok ? "sensor-tag active" : "sensor-tag";
      span.textContent = label;
      wrap.appendChild(span);
    }

    syncTargetMonitorOptions();

    const hintEl = $("pawnio-hint");
    const ps = telemetry.pawnio_status || "driver_not_installed";
    const hintMessages = {
      driver_not_installed: "PawnIO no instalado en este PC (instalar namazso.PawnIO para °C nativo de CPU).",
      needs_elevation: "Ejecuta SansiHUD como Administrador para leer °C de CPU con PawnIO.",
      missing_modules: "Falta la carpeta modules/ junto a sansihud.exe (IntelMSR.bin / AMDFamily17.bin).",
      unsupported_cpu: "CPU no compatible con módulos PawnIO (usa HWiNFO o LibreHardwareMonitor).",
      load_error: "No se pudo cargar el módulo PawnIO para tu CPU.",
    };
    if (telemetry.cpu_temp_c == null && ps !== "active" && ps !== "simulated") {
      hintEl.textContent = hintMessages[ps] || hintMessages.driver_not_installed;
      hintEl.hidden = false;
    } else {
      hintEl.hidden = true;
    }

    const fgBox = $("fg-game-hint");
    const fgText = $("fg-hint-text");
    const btnAddFg = $("btn-add-fg-game");
    const btnExclFg = $("btn-exclude-fg-app");
    if (telemetry.active_pid > 0 && telemetry.active_process) {
      const label = formatAppAndExe(lookupFriendlyAppName(telemetry.active_process), telemetry.active_process);
      if (telemetry.in_game) {
        fgText.textContent = `En juego: ${label}`;
        if (btnAddFg) btnAddFg.hidden = true;
        if (btnExclFg) btnExclFg.hidden = false;
        fgBox.hidden = false;
      } else if (!isExeExcluded(telemetry.active_process)) {
        fgText.textContent = `Detectado: ${label}`;
        if (btnAddFg) btnAddFg.hidden = false;
        if (btnExclFg) btnExclFg.hidden = true;
        fgBox.hidden = false;
      } else {
        fgBox.hidden = true;
      }
    } else {
      fgBox.hidden = true;
    }
  }

  // Arrastre libre de todo el bloque HUD por cualquier punto del monitor
  (function initHudDragAndResize() {
    let mode = null; // "move" | "resize"
    let startX = 0;
    let startY = 0;
    let origScreenX = 0;
    let origScreenY = 0;
    let origW = 300;
    let moved = false;
    let clickedWidget = null;

    elHudResize.addEventListener("pointerdown", (e) => {
      const sc = activeScene();
      if (!sc) return;
      e.stopPropagation();
      mode = "resize";
      startX = e.clientX;
      origW = sc.width;
      moved = false;
      elHudResize.setPointerCapture(e.pointerId);
    });

    elHudResize.addEventListener("pointermove", (e) => {
      if (mode !== "resize") return;
      const sc = activeScene();
      if (!sc) return;
      const pos = computeHudScreenPos(sc, stageMonitorW, stageMonitorH);
      const maxHudW = Math.max(120, Math.min(1440, stageMonitorW - pos.x));
      const nextW = Math.round(clamp(origW + (e.clientX - startX) / stageScale, 120, maxHudW));
      sc.width = nextW;
      $("sc-w").value = nextW;
      positionHudFrame();
      moved = true;
    });

    const endResize = () => {
      if (mode === "resize") {
        mode = null;
        if (moved) scheduleSyncScene();
      }
    };
    elHudResize.addEventListener("pointerup", endResize);
    elHudResize.addEventListener("pointercancel", endResize);

    elHudFrame.addEventListener("pointerdown", (e) => {
      if (e.target === elHudResize) return;
      const sc = activeScene();
      if (!sc) return;
      mode = "move";
      startX = e.clientX;
      startY = e.clientY;
      const pos = computeHudScreenPos(sc, stageMonitorW, stageMonitorH);
      origScreenX = pos.x;
      origScreenY = pos.y;
      moved = false;
      clickedWidget = e.target.closest(".hud-widget")?.dataset.widgetId || null;
      elHudFrame.setPointerCapture(e.pointerId);
      elHudFrame.focus({ preventScroll: true });
    });

    elHudFrame.addEventListener("pointermove", (e) => {
      if (mode !== "move") return;
      const sc = activeScene();
      if (!sc) return;
      const dxPx = e.clientX - startX;
      const dyPx = e.clientY - startY;
      if (!moved && Math.hypot(dxPx, dyPx) < 4) return;

      moved = true;
      elHudFrame.classList.add("dragging");

      const maxX = Math.max(0, stageMonitorW - sc.width);
      const maxY = Math.max(0, stageMonitorH - sc.height);
      let nextX = Math.round(clamp(origScreenX + dxPx / stageScale, 0, maxX));
      let nextY = Math.round(clamp(origScreenY + dyPx / stageScale, 0, maxY));

      const centerX = Math.round((stageMonitorW - sc.width) / 2);
      const centerY = Math.round((stageMonitorH - sc.height) / 2);

      if (!e.altKey && Math.abs(nextX - centerX) <= 12) {
        nextX = centerX;
        elSnapX.hidden = false;
      } else {
        elSnapX.hidden = true;
      }

      if (!e.altKey && Math.abs(nextY - centerY) <= 12) {
        nextY = centerY;
        elSnapY.hidden = false;
      } else {
        elSnapY.hidden = true;
      }

      sc.anchor = "custom";
      sc.offset_x = nextX;
      sc.offset_y = nextY;
      positionHudFrame();
      scheduleSyncScene();
    });

    const endMove = () => {
      if (mode !== "move") return;
      mode = null;
      elHudFrame.classList.remove("dragging");
      elSnapX.hidden = true;
      elSnapY.hidden = true;

      if (!moved && clickedWidget) {
        selectedWidgetId = clickedWidget;
        renderWidgetList();
        renderWidgetInspector();
        renderCanvas();
      } else if (moved) {
        scheduleSyncScene();
      }
    };
    elHudFrame.addEventListener("pointerup", endMove);
    elHudFrame.addEventListener("pointercancel", endMove);

    elHudFrame.addEventListener("keydown", (e) => {
      const sc = activeScene();
      if (!sc) return;
      const step = e.shiftKey ? 10 : 2;
      let dx = 0;
      let dy = 0;
      if (e.key === "ArrowLeft") dx = -step;
      else if (e.key === "ArrowRight") dx = step;
      else if (e.key === "ArrowUp") dy = -step;
      else if (e.key === "ArrowDown") dy = step;
      else return;

      e.preventDefault();
      const pos = computeHudScreenPos(sc, stageMonitorW, stageMonitorH);
      sc.anchor = "custom";
      sc.offset_x = Math.round(clamp(pos.x + dx, 0, pos.maxX));
      sc.offset_y = Math.round(clamp(pos.y + dy, 0, pos.maxY));
      positionHudFrame();
      announce(`HUD movido a X ${sc.offset_x}, Y ${sc.offset_y}`);
      scheduleSyncScene();
    });
  })();

  // Botones barra de elementos izquierda
  $("btn-add-widget").addEventListener("click", () => {
    const sc = activeScene();
    if (!sc) return;
    const metric = $("add-metric-select").value;
    const d = METRIC_DEFAULTS[metric] || METRIC_DEFAULTS.fps;
    const widget = {
      id: `w-${Date.now().toString(36)}`,
      metric,
      label: d.label,
      x: 8,
      y: 4,
      width: d.width,
      height: d.height,
      font_size: d.font_size,
      color: d.color,
      accent_color: "#93C5FDFF",
      show_label: d.show_label,
      show_colon: false,
      show_unit: metric !== "separator" && metric !== "custom_label" && metric !== "target_app",
      show_bar: false,
      warning_threshold: null,
      critical_threshold: null,
      warning_color: "#FBBF24FF",
      critical_color: "#EF4444FF",
      precision: d.precision,
      visible: true,
    };
    sc.widgets.push(widget);
    selectedWidgetId = widget.id;
    if (sc.height <= 64) autoAlignRow(sc, false);
    renderWidgetList();
    renderWidgetInspector();
    renderCanvas();
    scheduleSyncScene();
    announce(`${d.name} agregado`);
  });

  $("btn-delete-widget").addEventListener("click", () => {
    const sc = activeScene();
    if (!sc || !selectedWidgetId) return;
    const idx = sc.widgets.findIndex((w) => w.id === selectedWidgetId);
    sc.widgets = sc.widgets.filter((w) => w.id !== selectedWidgetId);
    selectedWidgetId = sc.widgets[Math.min(idx, sc.widgets.length - 1)]?.id || null;
    if (sc.height <= 64) autoAlignRow(sc, false);
    renderWidgetList();
    renderWidgetInspector();
    renderCanvas();
    scheduleSyncScene();
    announce("Elemento quitado");
  });

  function moveSelectedWidget(delta) {
    const sc = activeScene();
    if (!sc || !selectedWidgetId) return;
    const idx = sc.widgets.findIndex((w) => w.id === selectedWidgetId);
    const target = idx + delta;
    if (idx < 0 || target < 0 || target >= sc.widgets.length) return;
    const [item] = sc.widgets.splice(idx, 1);
    sc.widgets.splice(target, 0, item);
    if (sc.height <= 64) autoAlignRow(sc, false);
    renderWidgetList();
    renderWidgetInspector();
    renderCanvas();
    scheduleSyncScene();
  }

  $("btn-move-up").addEventListener("click", () => moveSelectedWidget(-1));
  $("btn-move-down").addEventListener("click", () => moveSelectedWidget(1));

  $("btn-toggle-widget-vis").addEventListener("click", () => {
    const sc = activeScene();
    const w = sc?.widgets.find((item) => item.id === selectedWidgetId);
    if (!w) return;
    w.visible = !w.visible;
    if (sc.height <= 64) autoAlignRow(sc, false);
    renderWidgetList();
    renderCanvas();
    scheduleSyncScene();
    announce(w.visible ? "Elemento visible" : "Elemento oculto");
  });

  $("btn-auto-layout").addEventListener("click", () => {
    const sc = activeScene();
    autoAlignRow(sc, true);
    renderWidgetList();
    renderWidgetInspector();
    announce("Elementos ordenados en fila");
  });

  // Atajos de posición en monitor
  document.querySelectorAll(".pos-btn[data-pos]").forEach((btn) => {
    btn.addEventListener("click", () => {
      const sc = activeScene();
      if (!sc) return;
      const p = btn.dataset.pos;
      if (p === "top_left" || p === "top_right" || p === "bottom_left" || p === "bottom_right") {
        sc.anchor = p;
        sc.offset_x = 16;
        sc.offset_y = 14;
      } else if (p === "top_center") {
        sc.anchor = "custom";
        sc.offset_x = Math.max(0, Math.round((stageMonitorW - sc.width) / 2));
        sc.offset_y = 14;
      } else if (p === "bottom_center") {
        sc.anchor = "custom";
        sc.offset_x = Math.max(0, Math.round((stageMonitorW - sc.width) / 2));
        sc.offset_y = Math.max(0, stageMonitorH - sc.height - 14);
      } else if (p === "center") {
        sc.anchor = "custom";
        sc.offset_x = Math.max(0, Math.round((stageMonitorW - sc.width) / 2));
        sc.offset_y = Math.max(0, Math.round((stageMonitorH - sc.height) / 2));
      }
      renderSceneForm();
      scheduleSyncScene();
      announce("Posición del HUD actualizada");
    });
  });

  $("sc-ox").addEventListener("input", () => {
    const sc = activeScene();
    if (!sc) return;
    const maxX = Math.max(0, stageMonitorW - sc.width);
    const maxY = Math.max(0, stageMonitorH - sc.height);
    const cur = computeHudScreenPos(sc, stageMonitorW, stageMonitorH);
    sc.anchor = "custom";
    sc.offset_x = Math.round(clamp(parseInt($("sc-ox").value || "0", 10), 0, maxX));
    sc.offset_y = clamp(cur.y, 0, maxY);
    positionHudFrame();
    scheduleSyncScene();
  });

  $("sc-oy").addEventListener("input", () => {
    const sc = activeScene();
    if (!sc) return;
    const maxX = Math.max(0, stageMonitorW - sc.width);
    const maxY = Math.max(0, stageMonitorH - sc.height);
    const cur = computeHudScreenPos(sc, stageMonitorW, stageMonitorH);
    sc.anchor = "custom";
    sc.offset_x = clamp(cur.x, 0, maxX);
    sc.offset_y = Math.round(clamp(parseInt($("sc-oy").value || "0", 10), 0, maxY));
    positionHudFrame();
    scheduleSyncScene();
  });

  elCanvasResSelect.addEventListener("change", () => {
    layoutMonitorStage();
    announce(`Lienzo cambiado a ${stageMonitorW}×${stageMonitorH}`);
  });

  $("preview-bg-mode").addEventListener("change", (e) => {
    elMonitorStage.className = `monitor-stage bg-${e.target.value}`;
  });

  $("btn-hud-magnify").addEventListener("click", (e) => {
    hudMagnify = !hudMagnify;
    e.currentTarget.setAttribute("aria-pressed", String(hudMagnify));
    positionHudFrame();
  });

  document.querySelectorAll(".swatch[data-color]").forEach((btn) => {
    btn.addEventListener("click", () => {
      const sc = activeScene();
      const w = sc?.widgets.find((item) => item.id === selectedWidgetId);
      if (!w) return;
      w.color = btn.dataset.color.toUpperCase() + "FF";
      $("w-color").value = btn.dataset.color;
      renderWidgetList();
      renderCanvas();
      scheduleSyncScene();
    });
  });

  $("bg-preset-transparent").addEventListener("click", () => {
    const sc = activeScene();
    if (!sc) return;
    sc.background_color = "#00000000";
    sc.border_width = 0;
    sc.text_shadow = true;
    renderSceneForm();
    renderCanvas();
    scheduleSyncScene();
  });

  $("bg-preset-solid").addEventListener("click", () => {
    const sc = activeScene();
    if (!sc) return;
    sc.background_color = "#14161BE0";
    sc.border_color = "#2E323BFF";
    sc.border_width = 1;
    sc.corner_radius = 6;
    renderSceneForm();
    renderCanvas();
    scheduleSyncScene();
  });

  elSceneSelect.addEventListener("change", () => {
    selectedWidgetId = null;
    sendWs({ type: "activate_scene", id: elSceneSelect.value });
  });

  elBtnOnlyGames.addEventListener("click", () => {
    const next = !(appConfig?.only_in_games ?? true);
    sendWs({ type: "set_only_in_games", only_in_games: next });
  });

  elBtnToggle.addEventListener("click", () => {
    const next = !(appConfig?.overlay_visible ?? true);
    sendWs({ type: "toggle_overlay", visible: next });
  });

  $("btn-new-scene").addEventListener("click", () => {
    const cur = activeScene();
    if (!cur) return;
    const copy = structuredClone(cur);
    copy.id = `custom-${Date.now()}`;
    copy.name = `${cur.name} (Copia)`;
    appConfig.scenes.push(copy);
    appConfig.active_scene_id = copy.id;
    selectedWidgetId = copy.widgets[0]?.id || null;
    sendWs({ type: "update_config", config: appConfig });
  });

  if (elBtnDeleteScene) {
    elBtnDeleteScene.addEventListener("click", () => {
      const cur = activeScene();
      if (!cur || !appConfig || appConfig.scenes.length <= 1 || isBuiltinPreset(cur.id)) {
        if (cur && isBuiltinPreset(cur.id)) {
          announce("Las plantillas predeterminadas no se pueden eliminar");
        }
        return;
      }
      selectedWidgetId = null;
      sendWs({ type: "delete_scene", id: cur.id });
      announce(`Escena ${cur.name} eliminada`);
    });
  }

  if (elTargetMonitor) {
    elTargetMonitor.addEventListener("change", () => {
      sendWs({ type: "set_target_monitor", target_monitor: elTargetMonitor.value });
      announce("Monitor de salida actualizado");
    });
  }

  const elBtnAddFg = $("btn-add-fg-game");
  if (elBtnAddFg) {
    elBtnAddFg.addEventListener("click", () => {
      const proc = telemetry?.active_process;
      if (!proc) return;
      sendWs({ type: "add_custom_game", name: proc });
      announce(`${proc} agregado a juegos`);
    });
  }

  const elBtnExcludeFg = $("btn-exclude-fg-app");
  if (elBtnExcludeFg) {
    elBtnExcludeFg.addEventListener("click", () => {
      const proc = telemetry?.active_process;
      if (!proc) return;
      sendWs({ type: "add_excluded_app", name: proc });
      announce(`${proc} excluido del overlay`);
    });
  }

  const elBtnResetPresets = $("btn-reset-presets");
  if (elBtnResetPresets) {
    elBtnResetPresets.addEventListener("click", () => {
      sendWs({ type: "reset_presets" });
      advDialog.close();
      announce("Escenas de fábrica restablecidas");
    });
  }

  elSceneForm.addEventListener("input", () => {
    const sc = activeScene();
    if (!sc) return;
    sc.name = $("sc-name").value || sc.name;
    sc.width = clamp(parseInt($("sc-w").value || "300", 10), 120, 1440);
    sc.height = clamp(parseInt($("sc-h").value || "30", 10), 24, 600);
    const alphaPct = parseInt($("sc-bg-alpha").value || "0", 10);
    $("sc-bg-alpha-val").textContent = `${alphaPct}%`;
    sc.background_color = combineHexAlpha($("sc-bg-color").value, alphaPct);
    sc.font_family = $("sc-font").value || "Bahnschrift";
    sc.refresh_hz = clamp(parseInt($("sc-hz").value || "4", 10), 1, 15);
    sc.text_shadow = $("sc-shadow").checked;
    renderCanvas();
    scheduleSyncScene();
  });

  elWidgetForm.addEventListener("input", () => {
    const sc = activeScene();
    const w = sc?.widgets.find((item) => item.id === selectedWidgetId);
    if (!w) return;
    w.label = $("w-label").value;
    w.precision = clamp(parseInt($("w-prec").value || "0", 10), 0, 3);
    w.show_label = $("w-show-label").checked;
    w.show_colon = $("w-show-colon").checked;
    w.show_unit = $("w-show-unit").checked;
    w.show_bar = $("w-show-bar").checked;
    w.x = parseInt($("w-x").value || "0", 10);
    w.y = parseInt($("w-y").value || "0", 10);
    w.width = Math.max(8, parseInt($("w-w").value || "72", 10));
    w.height = Math.max(14, parseInt($("w-h").value || "22", 10));
    w.font_size = clamp(parseFloat($("w-size").value || "15"), 10, 28);
    $("w-size-readout").textContent = `${w.font_size} px`;
    w.color = $("w-color").value.toUpperCase() + "FF";
    w.accent_color = $("w-accent").value.toUpperCase() + "FF";

    const warnStr = $("w-warn").value.trim();
    const critStr = $("w-crit").value.trim();
    w.warning_threshold = warnStr === "" ? null : parseFloat(warnStr);
    w.critical_threshold = critStr === "" ? null : parseFloat(critStr);

    renderWidgetList();
    renderCanvas();
    scheduleSyncScene();
  });

  elCaptureMode.addEventListener("change", () => {
    sendWs({ type: "set_capture_mode", mode: elCaptureMode.value });
  });

  elCustomGames.addEventListener("change", () => {
    if (!appConfig) return;
    appConfig.custom_games = elCustomGames.value
      .split(",")
      .map((s) => s.trim())
      .filter(Boolean);
    sendWs({ type: "update_config", config: appConfig });
  });

  function sendAutoHookConfig() {
    if (!appConfig) return;
    const checked = document.querySelector('input[name="auto_hook_mode"]:checked');
    const mode = checked ? checked.value : (appConfig.auto_hook_mode || "off");
    const rawGames = $("auto-hook-games-input")?.value || "";
    const games = rawGames
      .split(",")
      .map((s) => s.trim())
      .filter(Boolean);
    appConfig.auto_hook_mode = mode;
    appConfig.auto_hook_games = games;
    syncAutoHookControls();
    sendWs({ type: "set_auto_hook", mode, games });
    announce("Configuración de adaptación automática actualizada");
  }

  document.querySelectorAll('input[name="auto_hook_mode"]').forEach((radio) => {
    radio.addEventListener("change", sendAutoHookConfig);
  });
  const elAutoHookGamesInput = $("auto-hook-games-input");
  if (elAutoHookGamesInput) {
    elAutoHookGamesInput.addEventListener("change", sendAutoHookConfig);
  }

  if (!("commandForElement" in HTMLButtonElement.prototype)) {
    $("btn-open-advanced").addEventListener("click", () => advDialog.showModal());
    const btnCloseAdv = $("btn-close-advanced");
    if (btnCloseAdv) btnCloseAdv.addEventListener("click", () => advDialog.close());
  }

  function normalizeExeKey(raw) {
    const clean = String(raw || "").trim().replace(/^"+|"+$/g, "").split(/[\\/]/).pop() || "";
    if (!clean) return "";
    const lower = clean.toLowerCase();
    return lower.includes(".") ? lower : `${lower}.exe`;
  }

  function prettifyExeFallback(exeName) {
    const base = String(exeName || "").replace(/\.exe$/i, "");
    if (!base) return String(exeName || "");
    if (base === base.toLowerCase()) {
      return base.charAt(0).toUpperCase() + base.slice(1);
    }
    return base;
  }

  function lookupFriendlyAppName(exeName) {
    const key = normalizeExeKey(exeName);
    const hit = cachedProcesses.find((p) => normalizeExeKey(p.name) === key && p.app_name);
    return hit?.app_name || prettifyExeFallback(exeName);
  }

  function formatAppAndExe(appName, exeName) {
    const exe = String(exeName || "").trim();
    const app = String(appName || "").trim() || prettifyExeFallback(exe);
    return `${app} (${exe})`;
  }

  function isExeExcluded(exeName) {
    const target = normalizeExeKey(exeName);
    if (!target || !Array.isArray(appConfig?.excluded_apps)) return false;
    return appConfig.excluded_apps.some((item) => normalizeExeKey(item) === target);
  }

  function renderExcludedAppsChips() {
    const wrap = $("excluded-apps-chips");
    if (!wrap) return;
    wrap.innerHTML = "";
    const excluded = appConfig?.excluded_apps || [];
    if (excluded.length === 0) {
      const empty = document.createElement("span");
      empty.className = "system-subhint";
      empty.textContent = "Ninguna aplicación excluida manualmente.";
      wrap.appendChild(empty);
      return;
    }

    for (const exe of excluded) {
      const chip = document.createElement("span");
      chip.className = "excluded-chip";
      const labelText = formatAppAndExe(lookupFriendlyAppName(exe), exe);
      const txt = document.createElement("span");
      txt.textContent = labelText;

      const btn = document.createElement("button");
      btn.type = "button";
      btn.className = "btn btn-sm excluded-chip-remove";
      btn.textContent = "Quitar";
      btn.setAttribute("aria-label", `Quitar ${labelText} de aplicaciones excluidas`);
      btn.addEventListener("click", () => {
        sendWs({ type: "remove_excluded_app", name: exe });
        announce(`${labelText} quitada de exclusiones`);
      });

      chip.append(txt, btn);
      wrap.appendChild(chip);
    }
  }

  function buildUniqueActiveApps(procs) {
    const byExe = new Map();
    for (const p of procs) {
      const key = normalizeExeKey(p.name);
      if (!key) continue;
      const existing = byExe.get(key);
      if (!existing) {
        byExe.set(key, {
          key,
          name: p.name,
          app_name: p.app_name || prettifyExeFallback(p.name),
          has_window: Boolean(p.has_window),
          is_default_non_game: Boolean(p.is_default_non_game),
        });
      } else {
        if (p.has_window) existing.has_window = true;
        if (p.is_default_non_game) existing.is_default_non_game = true;
        if (p.app_name && (!existing.app_name || existing.app_name.toLowerCase() === existing.name.replace(/\.exe$/i, "").toLowerCase())) {
          existing.app_name = p.app_name;
        }
      }
    }

    const items = Array.from(byExe.values());
    items.sort((a, b) => {
      const aEx = isExeExcluded(a.name) ? 1 : 0;
      const bEx = isExeExcluded(b.name) ? 1 : 0;
      if (aEx !== bEx) return bEx - aEx;
      if (a.has_window !== b.has_window) return a.has_window ? -1 : 1;
      return a.app_name.localeCompare(b.app_name, "es", { sensitivity: "base" });
    });
    return items;
  }

  function renderExcludeAppList() {
    const listEl = $("exclude-app-list");
    if (!listEl) return;
    listEl.innerHTML = "";

    const rawQuery = ($("exclude-proc-search")?.value || "").trim();
    const q = rawQuery.toLowerCase();
    const apps = buildUniqueActiveApps(cachedProcesses).filter((item) => {
      if (!q) return true;
      return (
        item.app_name.toLowerCase().includes(q) ||
        item.name.toLowerCase().includes(q) ||
        formatAppAndExe(item.app_name, item.name).toLowerCase().includes(q)
      );
    });

    for (const item of apps) {
      const excluded = isExeExcluded(item.name);
      const li = document.createElement("li");
      li.className = excluded ? "process-row is-excluded" : "process-row";

      const info = document.createElement("div");
      info.className = "proc-info";

      const appStrong = document.createElement("span");
      appStrong.className = "proc-app-name";
      appStrong.textContent = item.app_name;

      const exeCode = document.createElement("span");
      exeCode.className = "proc-exe";
      exeCode.textContent = `(${item.name})`;

      info.append(appStrong, exeCode);

      if (excluded) {
        const badge = document.createElement("span");
        badge.className = "proc-badge";
        badge.textContent = "Excluida";
        info.appendChild(badge);
      } else if (item.has_window) {
        const badge = document.createElement("span");
        badge.className = "proc-badge active-win";
        badge.textContent = "Activa";
        info.appendChild(badge);
      }

      const fullLabel = formatAppAndExe(item.app_name, item.name);
      const btn = document.createElement("button");
      btn.type = "button";
      btn.className = excluded ? "btn btn-sm" : "btn btn-sm btn-primary";
      if (excluded) {
        btn.textContent = "Quitar";
        btn.setAttribute("aria-label", `Quitar ${fullLabel} de aplicaciones excluidas`);
        btn.addEventListener("click", () => {
          sendWs({ type: "remove_excluded_app", name: item.name });
          announce(`${fullLabel} quitada de exclusiones`);
        });
      } else {
        btn.textContent = "Excluir";
        btn.setAttribute("aria-label", `Excluir ${fullLabel} del overlay`);
        btn.addEventListener("click", () => {
          sendWs({ type: "add_excluded_app", name: item.name });
          announce(`${fullLabel} excluida del overlay`);
        });
      }

      li.append(info, btn);
      listEl.appendChild(li);
    }

    const manualExe = normalizeExeKey(rawQuery);
    const exactExists = apps.some((a) => a.key === manualExe);
    if (rawQuery && manualExe && !exactExists && !isExeExcluded(manualExe) && /^[\w.\- ]+$/.test(rawQuery)) {
      const li = document.createElement("li");
      li.className = "process-row";
      const info = document.createElement("span");
      info.className = "proc-info";
      info.textContent = `Excluir manualmente: ${manualExe}`;
      const btn = document.createElement("button");
      btn.type = "button";
      btn.className = "btn btn-sm btn-primary";
      btn.textContent = "Excluir";
      btn.setAttribute("aria-label", `Excluir ${manualExe} manualmente del overlay`);
      btn.addEventListener("click", () => {
        sendWs({ type: "add_excluded_app", name: manualExe });
        const searchInput = $("exclude-proc-search");
        if (searchInput) searchInput.value = "";
        announce(`${manualExe} excluida del overlay`);
      });
      li.append(info, btn);
      listEl.appendChild(li);
    } else if (listEl.children.length === 0) {
      const li = document.createElement("li");
      li.className = "system-subhint";
      li.textContent = cachedProcesses.length === 0
        ? "Pulsa «Actualizar lista» para cargar las aplicaciones en ejecución."
        : "No hay aplicaciones activas que coincidan con el filtro.";
      listEl.appendChild(li);
    }
  }

  async function loadProcesses() {
    const list = $("process-list");
    const exclList = $("exclude-app-list");
    if (list) list.innerHTML = "<li>Cargando…</li>";
    if (exclList && cachedProcesses.length === 0) exclList.innerHTML = "<li>Cargando aplicaciones activas…</li>";
    try {
      const res = await fetch("/api/processes", { cache: "no-store" });
      const procs = await res.json();
      cachedProcesses = Array.isArray(procs) ? procs : [];
      renderExcludedAppsChips();
      renderExcludeAppList();

      if (list) {
        list.innerHTML = "";
        for (const p of cachedProcesses) {
          const li = document.createElement("li");
          li.className = "process-row";
          const info = document.createElement("span");
          const label = formatAppAndExe(p.app_name, p.name);
          info.textContent = `${label} · PID ${p.pid}`;
          const btn = document.createElement("button");
          btn.type = "button";
          btn.className = "btn btn-sm";
          if (p.blocked_anticheat) {
            btn.disabled = true;
            btn.textContent = "Protegido";
          } else {
            btn.textContent = "Adjuntar";
            btn.setAttribute("aria-label", `Adjuntar hook DX11 a ${label} PID ${p.pid}`);
            btn.addEventListener("click", async () => {
              const r = await fetch("/api/hook/attach", {
                method: "POST",
                headers: { "Content-Type": "application/json" },
                body: JSON.stringify({ pid: p.pid }),
              });
              const data = await r.json();
              $("attach-feedback").textContent = data.message;
            });
          }
          li.append(info, btn);
          list.appendChild(li);
        }
      }
    } catch {
      if (list) list.innerHTML = "<li>Error consultando procesos.</li>";
      if (exclList) exclList.innerHTML = "<li>Error consultando aplicaciones activas.</li>";
    }
  }

  $("btn-open-advanced").addEventListener("click", () => {
    const sc = activeScene();
    if (sc) $("json-textarea").value = JSON.stringify(sc, null, 2);
    if (appConfig) {
      const hkT = $("hk-toggle");
      const hkC = $("hk-cycle");
      if (hkT) hkT.value = appConfig.toggle_hotkey || "F9";
      if (hkC) hkC.value = appConfig.cycle_scene_hotkey || "F10";
    }
    loadProcesses();
  });

  const elBtnSaveHotkeys = $("btn-save-hotkeys");
  if (elBtnSaveHotkeys) {
    elBtnSaveHotkeys.addEventListener("click", () => {
      const toggle_hotkey = ($("hk-toggle")?.value || "").trim() || "F9";
      const cycle_scene_hotkey = ($("hk-cycle")?.value || "").trim() || "F10";
      sendWs({ type: "set_hotkeys", toggle_hotkey, cycle_scene_hotkey });
      const fb = $("hk-feedback");
      if (fb) fb.textContent = "Aplicando atajos…";
      announce(`Atajos actualizados: ${toggle_hotkey} / ${cycle_scene_hotkey}`);
    });
  }
  $("btn-refresh-procs").addEventListener("click", loadProcesses);
  const elBtnRefreshExcl = $("btn-refresh-exclude-procs");
  if (elBtnRefreshExcl) elBtnRefreshExcl.addEventListener("click", loadProcesses);
  const elExclSearch = $("exclude-proc-search");
  if (elExclSearch) elExclSearch.addEventListener("input", renderExcludeAppList);

  $("btn-copy-json").addEventListener("click", async () => {
    try {
      await navigator.clipboard.writeText($("json-textarea").value);
      announce("JSON copiado");
    } catch {
      announce("Error al copiar");
    }
  });

  $("btn-apply-json").addEventListener("click", () => {
    try {
      const parsed = JSON.parse($("json-textarea").value);
      if (!parsed || typeof parsed.id !== "string" || !parsed.id.trim() || !Array.isArray(parsed.widgets)) {
        announce("JSON inválido: faltan los campos 'id' o 'widgets'");
        return;
      }
      sendWs({ type: "update_scene", scene: parsed });
      advDialog.close();
      announce("Escena JSON aplicada");
    } catch {
      announce("JSON inválido");
    }
  });

  if (!("closedBy" in HTMLDialogElement.prototype)) {
    const outside = (e, dlg) => {
      const r = dlg.getBoundingClientRect();
      return e.clientX < r.left || e.clientX > r.right || e.clientY < r.top || e.clientY > r.bottom;
    };
    for (const dlg of document.querySelectorAll('dialog[closedby="any"]')) {
      let pressedOutside = false;
      dlg.addEventListener("pointerdown", (e) => { pressedOutside = outside(e, dlg); });
      dlg.addEventListener("pointerup", (e) => { if (pressedOutside && outside(e, dlg)) dlg.close(); });
    }
  }

  if (!("focusGroup" in HTMLElement.prototype)) {
    const bar = document.querySelector('[role="toolbar"]');
    if (bar) {
      const items = Array.from(bar.querySelectorAll("button, select"));
      items.forEach((el, i) => { el.tabIndex = i === 0 ? 0 : -1; });
      bar.addEventListener("focusin", ({ target }) => {
        if (items.includes(target)) items.forEach((el) => { el.tabIndex = el === target ? 0 : -1; });
      });
      bar.addEventListener("keydown", (e) => {
        const idx = items.indexOf(document.activeElement);
        if (idx === -1) return;
        const delta = e.key === "ArrowRight" ? 1 : e.key === "ArrowLeft" ? -1 : 0;
        if (delta !== 0) {
          e.preventDefault();
          items[(idx + delta + items.length) % items.length].focus();
        } else if (e.key === "Home") {
          e.preventDefault();
          items[0].focus();
        } else if (e.key === "End") {
          e.preventDefault();
          items[items.length - 1].focus();
        }
      });
    }
  }

  new ResizeObserver(() => layoutMonitorStage()).observe(elStageViewport);

  function renderSystemStatus() {
    const chkAuto = $("chk-autostart");
    const statusEl = $("autostart-status");
    const elevBox = $("elevation-advice-box");
    const chkSkip = $("chk-skip-elevation");
    const advSkip = $("adv-skip-elevation");

    if (chkSkip && appConfig) chkSkip.checked = Boolean(appConfig.skip_elevation_prompt);
    if (advSkip && appConfig) advSkip.checked = Boolean(appConfig.skip_elevation_prompt);

    if (!systemStatus) return;

    if (chkAuto) chkAuto.checked = Boolean(systemStatus.autostart_enabled);
    if (statusEl) {
      if (systemStatus.autostart_enabled) {
        statusEl.textContent =
          systemStatus.autostart_mode === "elevated_task"
            ? "Modo elevado activo (sin UAC al iniciar sesión)"
            : "Activo en inicio de sesión de usuario";
        statusEl.hidden = false;
      } else {
        statusEl.hidden = true;
      }
    }

    if (elevBox) {
      elevBox.hidden = Boolean(systemStatus.is_elevated);
    }

    const hkFb = $("hk-feedback");
    if (hkFb) {
      if (systemStatus.hotkey_warning) {
        hkFb.textContent = systemStatus.hotkey_warning;
      } else if (hkFb.textContent === "Aplicando atajos…") {
        hkFb.textContent = "Atajos registrados correctamente.";
      }
    }

    const adaptiveHintEl = $("adaptive-hint");
    if (adaptiveHintEl) {
      if (systemStatus.adaptive_hint) {
        adaptiveHintEl.textContent = systemStatus.adaptive_hint;
        adaptiveHintEl.hidden = false;
      } else {
        adaptiveHintEl.hidden = true;
      }
    }

    const dllMissingEl = $("hook-dll-missing-hint");
    if (dllMissingEl) {
      dllMissingEl.hidden = Boolean(systemStatus.hook_dll_available);
    }
  }

  function renderVersionLabels() {
    const verEl = $("app-version");
    if (verEl && appVersion) verEl.textContent = `v${appVersion}`;
    const aboutEl = $("about-version");
    if (aboutEl && appVersion) aboutEl.textContent = `SansiHUD v${appVersion}`;
    const aboutSum = $("about-summary");
    if (aboutSum && appVersion) aboutSum.textContent = `Acerca de y Licencias (v${appVersion})`;
  }

  const elChkAutostart = $("chk-autostart");
  if (elChkAutostart) {
    elChkAutostart.addEventListener("change", async () => {
      const target = elChkAutostart.checked;
      elChkAutostart.disabled = true;
      try {
        const res = await fetch("/api/system/autostart", {
          method: "POST",
          headers: { "Content-Type": "application/json" },
          body: JSON.stringify({ enabled: target }),
        });
        const data = await res.json();
        if (data.system) systemStatus = data.system;
        renderSystemStatus();
        announce(data.message || (target ? "Inicio automático activado" : "Inicio automático desactivado"));
      } catch {
        elChkAutostart.checked = !target;
        announce("No se pudo actualizar el inicio automático");
      } finally {
        elChkAutostart.disabled = false;
      }
    });
  }

  const elBtnRelaunchAdmin = $("btn-relaunch-admin");
  if (elBtnRelaunchAdmin) {
    elBtnRelaunchAdmin.addEventListener("click", async () => {
      try {
        const res = await fetch("/api/system/relaunch-admin", { method: "POST" });
        const data = await res.json();
        announce(data.message || "Solicitando elevación...");
      } catch {
        announce("No se pudo solicitar elevación");
      }
    });
  }

  for (const skipId of ["chk-skip-elevation", "adv-skip-elevation"]) {
    const elSkip = $(skipId);
    if (elSkip) {
      elSkip.addEventListener("change", () => {
        const skip = elSkip.checked;
        if (appConfig) appConfig.skip_elevation_prompt = skip;
        sendWs({ type: "set_skip_elevation_prompt", skip });
        renderSystemStatus();
        announce(skip ? "Aviso al iniciar omitido" : "Aviso al iniciar activado");
      });
    }
  }

  function connectWs() {
    const proto = location.protocol === "https:" ? "wss:" : "ws:";
    ws = new WebSocket(`${proto}//${location.host}/ws`);
    ws.addEventListener("open", () => {
      elConn.textContent = "Conectado";
      elConn.className = "pill ok";
    });
    ws.addEventListener("close", () => {
      elConn.textContent = "Reconectando…";
      elConn.className = "pill warn";
      setTimeout(connectWs, 1200);
    });
    ws.addEventListener("message", (ev) => {
      const msg = JSON.parse(ev.data);
      if (msg.type === "full_state") {
        appVersion = msg.app_version || "";
        appConfig = msg.config;
        telemetry = msg.telemetry;
        systemStatus = msg.system || null;
        if (Array.isArray(msg.builtin_preset_ids)) {
          builtinPresetIds = new Set(msg.builtin_preset_ids);
        }
        renderVersionLabels();
        renderTopbar();
        renderTelemetrySummary();
        renderSystemStatus();
        renderExcludedAppsChips();
        renderExcludeAppList();
        layoutMonitorStage();
        renderSceneForm();
        renderWidgetList();
        renderWidgetInspector();
        renderCanvas();
      } else if (msg.type === "config_updated") {
        appConfig = msg.config;
        renderTopbar();
        renderTelemetrySummary();
        renderSystemStatus();
        renderExcludedAppsChips();
        renderExcludeAppList();
        renderSceneForm();
        renderWidgetList();
        renderWidgetInspector();
        renderCanvas();
      } else if (msg.type === "system_status_updated") {
        systemStatus = msg.system;
        renderSystemStatus();
      } else if (msg.type === "telemetry") {
        telemetry = msg.telemetry;
        renderTelemetrySummary();
        refreshLiveValuesInPlace();
      }
    });
  }

  layoutMonitorStage();
  connectWs();
})();
