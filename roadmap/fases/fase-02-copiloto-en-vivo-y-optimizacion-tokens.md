# Fase 2: Colaboración en Vivo (Modo Copiloto) y Optimización de Tokens

| Campo | Valor |
|---|---|
| **Objetivo** | Materializar el Pilar 1 (Modo Copiloto en vivo sin reinicios) junto con el motor de ahorro de tokens, feedback determinista *parse-only* y `/undo` seguro. |
| **Prerequisito (Entrada)** | `Fase 1` completada (`KB-010..014` en `Hecho`). |
| **Gate de Salida** | Usuario puede colaborar en vivo en TUI, redirigir sin reiniciar, pausar/reanudar, recibir feedback determinista y revertir cambios con `/undo` manteniendo `0%` CPU en reposo. |

---

## Alcance de la Fase

- **Requisitos**: `RF-001`..`RF-008`, `RF-023`, `RF-031`..`RF-033`, `RF-038`, `RF-039`, `RNF-001`, `RNF-005`, `RNF-009`.
- **Optimizaciones / Presupuestos**: `OPT-004`, `OPT-007`..`OPT-011`, `OPT-013`.
- **Criterios vinculados**: `CA-001`, `CA-002`, `CA-010`, `CA-011`, `CA-015`, `CA-017`.

---

## Tarjetas Kanban de la Fase

| ID | Título | Clase de Servicio | Requisitos / Optimizaciones | Criterios de Salida |
|---|---|---|---|---|
| **KB-015** | Interfaz TUI reactiva de Modo Copiloto: visibilidad en vivo, 2 pestañas y resumen por turno (`0%` idle CPU) | `Feature P0` | `RF-001..003`, `RF-023`, `RF-038`, `RNF-001`, `RNF-005`, `OPT-004` | Barra de 2 pestañas (`[1:COPILOTO]`/`[2:AUTÓNOMO]`), colaboración en vivo protagonista + bloque secundario siempre visible de tokens/cuotas (`DP-021`), Skills (`Ctrl+K`) y detalle Cuotas (`q`) como modales, streaming en `80x24+` con `0%` CPU en reposo. |
| **KB-016** | Composer en vivo: encolado de mensajes, redirección (*steering*) sin reinicio, pausa/reanudación y atajos HDD | `Feature P0` | `RF-004..008`, `RNF-001`, `CA-001`, `CA-002` | Escribir y encolar mientras el agente trabaja, steering inmediato sin perder contexto, recuperación de cola, pausa puntual, reanudación exacta, selector HDD (`Alt+H`) y promoción `/dispatch`. |
| **KB-017** | Optimizador de contexto: *Read Ledger* SHA-256, *outlines*, búsqueda nativa, *folding* y compactación | `Presupuesto / Rendimiento` | `OPT-007`, `OPT-008`, `OPT-009`, `CA-010` | Bloqueo de sobreescritura sin lectura completa, omisión de relecturas sin cambios, *outlines*, plegado de salidas envejecidas y compactación automática. |
| **KB-018** | Feedback determinista: bus de eventos, *Change Observer* + watcher nativo y chequeos *parse-only* | `Feature P0` | `RNF-009`, `OPT-010`, `OPT-011` | Reporte incremental de archivos tocados, alertas de *stale reads* y chequeos sintácticos *parse-only* acotados auditados por `security-privacy-auditor`. |
| **KB-019** | Snapshots locales no intrusivos para `/undo`, `/redo` y `/restore` sin modificar `.git` | `Feature P0` | `OPT-013`, `CA-011` | Reversión bit-a-bit de cambios por turno con cuotas de espacio y limpieza en background, verificando integridad intacta del `.git` del usuario. |
| **KB-039** | Motor HDD en Modo Copiloto: máquina de 10 estados, bloqueo pre-`DEV`, Matriz de Decisión (`Alt+M`), Crítico Adversarial y pipelining (`<= 2`) | `Feature P0` | `RF-031..033`, `CA-015` | Perfiles `Rápido`/`Estándar`/`Profundo`, esquema completo de los 9 artefactos HDD con cabecera reflexiva de 4 preguntas en `<brisa_data_dir>` (`/design export` opcional), `WriteGatePolicy` pre-`DEV`, `spec_hash` vinculante, `INCUBATE` durable, `BACKTRACK` limpio, scouts paralelos, 3 horizontes (*Inner*/*Outer*/*Meta Loop*) y tope `<= 2` flujos cognitivos (`ADR-009`). |
| **KB-044** | Integración TDD en Modo Copiloto TUI (`/tdd`, badge de fase, `/tdd strict`, `/tdd amend`) y acople con HDD `DEV`/`BACKTRACK` | `Feature P0` | `RF-039`, `OPT-005`, `OPT-015`, `CA-017` | Comandos `/tdd [on|off|status|strict|amend]`, badge `[TDD: RED|STUB|GREEN|REFACTOR]` en `80x24+`, notas con nonce sin mutar schema de herramientas (`OPT-005`), activación automática en HDD `Estándar`/`Profundo` (`DP-022`) y limpieza ante `BACKTRACK`. |
| **KB-046** | Transparencia continua de progreso: checklist vivo `update_steps`, enforcement `Strict`/`Advisory`, persistencia y panel `80x24+` | `Feature P0` | `RF-041`, `RNF-003..005`, `OPT-005`, `OPT-015`, `CA-018` | 7.ª herramienta fija `update_steps`, `SharedProgressWriteGate`, nudge pre-`EndTurn`, persistencia `StepsUpdated`, franja/panel vivo (`Alt+T`) y sincronización automática de `FlowRow.progress_pct`. |

---

## Riesgos de la Fase y Mitigación

- **Riesgo**: Bloqueo de escritura del usuario durante ráfagas SSE o tool calls. **Mitigación**: arquitectura reactiva sin bloqueos en hilo UI y pruebas PTY en `KB-016`.
- **Riesgo**: Ejecución accidental de código del proyecto en chequeos automáticos. **Mitigación**: revisión obligatoria de `security-privacy-auditor` en `KB-018`.
