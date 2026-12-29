# Fase 2: Colaboración en Vivo (Modo Copiloto) y Optimización de Tokens

| Campo | Valor |
|---|---|
| **Objetivo** | Materializar el Pilar 1 (Modo Copiloto en vivo sin reinicios) junto con el motor de ahorro de tokens, feedback determinista *parse-only* y `/undo` seguro. |
| **Prerequisito (Entrada)** | `Fase 1` completada (`KB-010..014` en `Hecho`). |
| **Gate de Salida** | Usuario puede colaborar en vivo en TUI, redirigir sin reiniciar, pausar/reanudar, recibir feedback determinista y revertir cambios con `/undo` manteniendo `0%` CPU en reposo. |

---

## Alcance de la Fase

- **Requisitos**: `RF-001`..`RF-008`, `RF-023`, `RNF-001`, `RNF-005`, `RNF-009`.
- **Optimizaciones / Presupuestos**: `OPT-004`, `OPT-007`..`OPT-011`, `OPT-013`.
- **Criterios vinculados**: `CA-001`, `CA-002`, `CA-010`, `CA-011`.

---

## Tarjetas Kanban de la Fase

| ID | Título | Clase de Servicio | Requisitos / Optimizaciones | Criterios de Salida |
|---|---|---|---|---|
| **KB-015** | Interfaz TUI reactiva de Modo Copiloto: visibilidad en vivo y resumen por turno (`0%` idle CPU) | `Feature P0` | `RF-001..003`, `RF-023`, `RNF-001`, `RNF-005`, `OPT-004` | Streaming visual de pasos, herramientas, progreso de archivos y resumen por turno en `80x24+` con `0%` CPU en reposo. |
| **KB-016** | Composer en vivo: encolado de mensajes, redirección (*steering*) sin reinicio y pausa/reanudación | `Feature P0` | `RF-004..008`, `RNF-001`, `CA-001`, `CA-002` | Escribir y encolar mientras el agente trabaja, steering inmediato sin perder contexto, recuperación de cola, pausa puntual y reanudación exacta. |
| **KB-017** | Optimizador de contexto: *Read Ledger* SHA-256, *outlines*, búsqueda nativa, *folding* y compactación | `Presupuesto / Rendimiento` | `OPT-007`, `OPT-008`, `OPT-009`, `CA-010` | Bloqueo de sobreescritura sin lectura completa, omisión de relecturas sin cambios, *outlines*, plegado de salidas envejecidas y compactación automática. |
| **KB-018** | Feedback determinista: bus de eventos, *Change Observer* + watcher nativo y chequeos *parse-only* | `Feature P0` | `RNF-009`, `OPT-010`, `OPT-011` | Reporte incremental de archivos tocados, alertas de *stale reads* y chequeos sintácticos *parse-only* acotados auditados por `security-privacy-auditor`. |
| **KB-019** | Snapshots locales no intrusivos para `/undo`, `/redo` y `/restore` sin modificar `.git` | `Feature P0` | `OPT-013`, `CA-011` | Reversión bit-a-bit de cambios por turno con cuotas de espacio y limpieza en background, verificando integridad intacta del `.git` del usuario. |

---

## Riesgos de la Fase y Mitigación

- **Riesgo**: Bloqueo de escritura del usuario durante ráfagas SSE o tool calls. **Mitigación**: arquitectura reactiva sin bloqueos en hilo UI y pruebas PTY en `KB-016`.
- **Riesgo**: Ejecución accidental de código del proyecto en chequeos automáticos. **Mitigación**: revisión obligatoria de `security-privacy-auditor` en `KB-018`.
