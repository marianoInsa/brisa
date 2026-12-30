# SPIKE-03: TUI Reactiva, Colaboración en Vivo y Panel Autónomo

| Campo | Valor |
|---|---|
| **ID** | `SPIKE-03` |
| **Tarjeta Kanban** | `KB-003` |
| **Título** | TUI reactiva, colaboración en vivo y Panel Autónomo |
| **Time-box** | 2 días |
| **Estado** | `Cerrado` |
| **ADRs que desbloquea** | `ADR-003` |

---

## 1. Pregunta de Decisión

> ¿Qué arquitectura de interfaz en terminal permite ofrecer simultáneamente un Modo Copiloto en vivo (con cola de mensajes, *steering* inmediato y pausa), un Panel Autónomo multi-flujo con alertas y cuotas por proveedor, y modos texto plano/estructurado (`--plain`, `--json`) con degradación progresiva (`DEC 2026`, Kitty Keyboard, TrueColor, OSC 8/52/9 y layout `>= 140` cols) cumpliendo `0%` CPU en reposo y legibilidad desde `80x24`?

## 2. Requisitos Vinculados

- **Funcionales (`RF`)**: `RF-001`..`RF-008`, `RF-016`..`RF-020`, `RF-022`, `RF-023`
- **No Funcionales (`RNF`)**: `RNF-001`, `RNF-004`, `RNF-005`
- **Optimizaciones / Presupuestos (`OPT`)**: `OPT-001`, `OPT-004`
- **Decisiones Pendientes (`DP`)**: `DP-003`, `DP-010`, `DP-012`

## 3. Restricciones No Negociables

1. `0%` CPU en reposo (redibujado exclusivo ante eventos de teclado, resize, tokens SSE o cambios de estado).
2. La entrada de texto del usuario (composer) nunca debe bloquearse mientras el agente espera red o ejecuta herramientas.
3. Transición instantánea Panel Autónomo ↔ Modo Copiloto conservando historial, scroll y borrador escrito.

## 4. Alternativas a Evaluar

### Alternativa A: `ratatui` + `crossterm` en loop reactivo único (`select!`) + backend `--plain`
- **Descripción**: Motor TUI retenido/inmediato sobre `ratatui` escuchando eventos de terminal y canal de estado del núcleo mediante multiplexación asíncrona.
- **Ventajas**: Layouts adaptativos robustos para `80x24+`, tablas, barras de progreso, paneles divididos y excelente soporte multiplataforma.
- **Desventajas / Riesgos**: Requiere controlar cuidadosamente buffers de scrollback y tamaño en binario.

### Alternativa B: Renderer ANSI directo ligero sin framework de widgets
- **Descripción**: Escritura directa de secuencias ANSI VT100 sobre `crossterm`/`termios`.
- **Ventajas**: Máximo control del scrollback nativo de terminal y mínima huella binaria.
- **Desventajas / Riesgos**: Alto costo de desarrollo y bugs al gestionar layouts complejos como el Panel Autónomo multi-flujo y diálogos de aprobación.

### Alternativa C: Híbrido — Copiloto en flujo inline ANSI + Panel Autónomo en pantalla alterna (`ratatui`)
- **Descripción**: Mantener el chat/Copiloto con scrollback natural o vista inline y conmutar a pantalla alterna solo en el Panel Autónomo y gestor de habilidades.
- **Ventajas**: Combina copy-paste natural en terminal con panel panorámico estructurado.
- **Desventajas / Riesgos**: Mayor complejidad al sincronizar transiciones entre modo inline y pantalla alterna.

## 5. Criterios Ponderados de Evaluación

| Criterio | Peso (%) | Cómo se mide | Alt. A | Alt. B | Alt. C |
|---|---:|---|---:|---:|---:|
| UX Terminal / Baja Fricción | 35% | Fluidez composer, copy-paste, claridad `80x24` | 4.0 | 3.0 | 4.0 |
| Presupuestos Rust / Rendimiento | 25% | 0% idle CPU, latencia de frame, tamaño binario | 4.0 | 5.0 | 4.0 |
| Simplicidad (1 Dev + Agentes) | 25% | Mantenibilidad de vistas y tests PTY | 5.0 | 2.0 | 2.0 |
| Portabilidad (Linux/Windows Tier 1) | 15% | Comportamiento en Linux TTY/SSH y Windows ConPTY | 5.0 | 3.0 | 3.0 |
| **Total Ponderado** | **100%** | **Sobre 5.00** | **4.40** | **3.25** | **3.35** |

## 6. Prueba de Concepto (PoC) Mínima Verificable

- **Arquitectura definida en `brisa-tui`**:
  - **Loop reactivo único (`0%` CPU en reposo)**: `tokio::select!` sobre `crossterm::event::EventStream`, canal `CoreEvent` y timer de *coalescing* `<= 16 ms` armado **solo** cuando `dirty == true` durante streaming SSE activo (`std::future::pending()` en reposo).
  - **Degradación progresiva (`DP-003`)**: `DEC 2026` (Synchronized Output), Kitty Keyboard Protocol con limpieza garantizada y fallback para Windows ConPTY/SSH, escala de color `TrueColor → 256 → 16 → NO_COLOR`, `OSC 8/52/9/777` y layout responsivo (`80x24` base, `>= 120` expandido, `>= 140` panorámico).
  - **Backends `--plain` y `--json` (`RF-023`)**: abstracción común `UiSink` (`TuiSink`, `PlainSink` para pipes/scripts, `JsonSink` NDJSON versionado).
  - **Composer, *steering*, `Ctrl+P` y cuotas (`DP-010`, `DP-012`, `RNF-004`)**: entrada siempre activa con cola editable (`Enter`/`Up`/`Esc`), máquina de estados `SteeringPending -> SteerApplied`, pausa (`Ctrl+Space`/`Space`), preservación ortogonal de `CopilotState` y `PanelState` al alternar `Ctrl+P`, y vista detallada de cuotas/métricas (`q`/`m`).
- **Alcance de la PoC**: Prototipo `ratatui` + `crossterm` + `tokio` simulando deltas cada 20 ms durante 5 s seguido de 10 s de reposo, inyección de teclas en composer, 4 flujos en Panel + alerta `input_required` y alternancia `Ctrl+P`.
- **Criterio de éxito de la PoC**: `0.0%` CPU en reposo durante 10 s, 100% de teclas preservadas durante ráfagas, `Ctrl+P` sin pérdida de borrador ni scroll y renderizado limpio en `80x24` y `140x40` en Linux y Windows ConPTY.
- **Evidencia adjunta / notas**: **Verificada empíricamente (`2026-12-29`, `rustc 1.101.0`, `brisa-poc --poc-tui`)**: `POC_TUI_OK: deltas=100 redraws=1 keys_kept=40 layouts=80x24,140x40` con loop `tokio::select!`, coalescing `<= 16 ms`, `Ctrl+P` conservando borrador/cola, renderizado `TestBackend` en `80x24` y `140x40`, y `0` ticks CPU en reposo (`--idle-bench`). *(Validación ConPTY Windows en `KB-010`)*.

## 7. Hallazgos y Recomendación

- **Alternativa recomendada**: **Alternativa A** — `ratatui` + `crossterm` en loop reactivo único `tokio::select!` + backends `--plain` y `--json` sobre `UiSink` (`4.40 / 5.00`).
- **Justificación**: Único equilibrio sostenible para 1 dev + agentes en Linux y Windows Tier 1 (ConPTY) que cubre tablas multi-flujo, modales, degradación progresiva `DP-003` y `0%` CPU en reposo (`OPT-004`).
- **Borrador emitido**: [ADR-003](../adrs/ADR-003-tui-reactiva-copiloto-y-panel-autonomo.md) (`Estado: Propuesto`).

## 8. Checklist de Cierre (DoD del Spike)

- [x] Al menos 3 alternativas evaluadas.
- [x] Tabla ponderada completada (`4.40 / 5.00` para Alt. A).
- [x] PoC verificada empíricamente en Linux (`80x24` y `140x40`) tras instalar `rustup` (`deltas=100`, `redraws=1`, `keys_kept=40`; ConPTY Windows en CI `KB-010`).
- [x] Borrador de `ADR-003` redactado usando la [plantilla de ADR](../plantillas/plantilla-adr.md).
- [x] Aprobación humana registrada antes de mover a `Hecho`.
