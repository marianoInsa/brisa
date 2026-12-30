# Tablero Kanban Maestro — Brisa

> Reglas de flujo, límites WIP y políticas DoR/DoD en [kanban-operativo.md](kanban-operativo.md).  
> **Gate Arquitectónico activo**: ninguna tarjeta de `Fase 1+` puede pasar a `En Progreso` hasta cerrar `KB-001`..`KB-008` (`SPIKE-01..07` + `ADR-001..008`).

---

## Resumen de WIP Actual

| Columna | WIP Actual | WIP Máximo | Estado |
|---|---:|---:|---|
| **Ready / Refinado** | 1 | 4 | Disponible (`KB-008`; Fase 1 bloqueada por Gate Arquitectónico) |
| **En Investigación (Spikes)** | 0 | 2 | Disponible |
| **En Progreso** | 0 | 2 | Disponible (bloqueado hasta Gate Arquitectónico para Fase 1+) |
| **En Revisión / QA** | 0 | 2 | Disponible |
| **Bloqueado** | 0 | Alerta >48h | Limpio |
| **Hecho (Done)** | 8 | — | `KB-001`..`KB-007`, `KB-009` |

---

## Ready / Refinado (WIP: 1/4)

| ID | Título | Fase | Clase | Referencia |
|---|---|---|---|---|
| **KB-008** | Aprobación formal de `ADR-001..008` y presupuestos base en CI | Fase 0 | `Operación / QA` | [Fase 0](fases/fase-00-descubrimiento-y-spikes.md) |

---

## En Investigación (Spikes) (WIP: 0/2)

| ID | Título | Fase | Clase | Referencia |
|---|---|---|---|---|
| — | *(Vacío — listo para iniciar verificación empírica de `KB-008`)* | — | — | — |

---

## En Progreso (WIP: 0/2)

| ID | Título | Fase | Clase | Referencia |
|---|---|---|---|---|
| — | *(Vacío)* | — | — | — |

---

## En Revisión / QA (WIP: 0/2)

| ID | Título | Fase | Clase | Referencia |
|---|---|---|---|---|
| — | *(Vacío)* | — | — | — |

---

## Bloqueado

| ID | Título | Motivo de Bloqueo | Referencia |
|---|---|---|---|
| — | *(Sin bloqueos)* | — | — |

---

## Hecho (Done)

| ID | Título | Fase | Fecha Cierre | Referencia |
|---|---|---|---|---|
| **KB-001** | Ejecutar `SPIKE-01`: Arquitectura Rust, workspace y presupuestos CI *(PoC empírica pendiente de `rustup` antes de `KB-008`)* | Fase 0 | `2026-12-29` | [SPIKE-01](spikes/SPIKE-01-arquitectura-rust-y-presupuestos.md) |
| **KB-002** | Ejecutar `SPIKE-02`: Protocolo LLM multi-proveedor, caching y tokens *(PoC empírica pendiente de `rustup` antes de `KB-008`)* | Fase 0 | `2026-12-29` | [SPIKE-02](spikes/SPIKE-02-protocolo-llm-multiproveedor-y-eficiencia-tokens.md) |
| **KB-003** | Ejecutar `SPIKE-03`: TUI reactiva, colaboración en vivo y Panel Autónomo *(PoC empírica pendiente de `rustup` antes de `KB-008`)* | Fase 0 | `2026-12-29` | [SPIKE-03](spikes/SPIKE-03-tui-terminal-colaboracion-en-vivo-y-panel.md) |
| **KB-004** | Ejecutar `SPIKE-04`: Feedback determinista, watchers nativos, sesiones y `/undo` *(PoC empírica pendiente de `rustup` antes de `KB-008`)* | Fase 0 | `2026-12-29` | [SPIKE-04](spikes/SPIKE-04-feedback-determinista-watchers-y-undo.md) |
| **KB-005** | Ejecutar `SPIKE-05`: Motor de aprendizaje proactivo y gestión de habilidades *(PoC empírica pendiente de `rustup` antes de `KB-008`)* | Fase 0 | `2026-12-29` | [SPIKE-05](spikes/SPIKE-05-motor-aprendizaje-proactivo-y-habilidades.md) |
| **KB-006** | Ejecutar `SPIKE-06`: Protocolo A2A, coordinación multi-agente y seguridad *(PoC empírica pendiente de `rustup` antes de `KB-008`)* | Fase 0 | `2026-12-29` | [SPIKE-06](spikes/SPIKE-06-protocolo-a2a-coordinacion-multiagente-y-seguridad.md) |
| **KB-007** | Ejecutar `SPIKE-07`: Prototipo UX terminal y cierre de `DP-001..016` | Fase 0 | `2026-12-29` | [SPIKE-07](spikes/SPIKE-07-prototipo-ux-terminal-y-cierre-dp.md) |
| **KB-009** | Definir política de privacidad local, permisos y contrato de sesiones/habilidades | Fase 0 | `2026-12-29` | [PRIVACIDAD_Y_CONTRATO_DATOS.md](../docs/PRIVACIDAD_Y_CONTRATO_DATOS.md) |

---

## Backlog Priorizado por Fase

### Fase 0 — Descubrimiento y Spikes (Pendiente de Refinado)
| ID | Título | Clase | Referencia |
|---|---|---|---|
| — | *(Todas las tarjetas de Fase 0 en `Ready`, `En Investigación` o `Hecho`)* | — | — |

### Fase 1 — Fundaciones Rust, Multi-Proveedor y Núcleo del Harness
| ID | Título | Clase | Referencia |
|---|---|---|---|
| **KB-010** | Scaffolding workspace Rust, CI (`test`/`clippy`/`fmt`) y gates de presupuesto (`OPT-001..004`) | `Presupuesto / Rendimiento` | [Fase 1](fases/fase-01-fundaciones-rust-y-nucleo-harness.md) |
| **KB-011** | Capa multi-proveedor LLM, HTTP/TLS persistente, SSE streaming y catálogo de prompt caching | `Feature P0` | [Fase 1](fases/fase-01-fundaciones-rust-y-nucleo-harness.md) |
| **KB-012** | Núcleo mínimo de herramientas, concurrencia paralela de lecturas y modo `--plain`/one-shot | `Feature P0` | [Fase 1](fases/fase-01-fundaciones-rust-y-nucleo-harness.md) |
| **KB-013** | Sesiones persistentes *append-only* (`resume`/`fork`/`handoff`), crash recovery y `usage.jsonl` | `Feature P0` | [Fase 1](fases/fase-01-fundaciones-rust-y-nucleo-harness.md) |
| **KB-014** | Motor de seguridad base: modos de aprobación, aislamiento de API keys y anti-injection | `Seguridad / Privacidad` | [Fase 1](fases/fase-01-fundaciones-rust-y-nucleo-harness.md) |

### Fase 2 — Colaboración en Vivo (Modo Copiloto) y Optimización de Tokens
| ID | Título | Clase | Referencia |
|---|---|---|---|
| **KB-015** | Interfaz TUI reactiva de Modo Copiloto: visibilidad en vivo y resumen por turno (`0%` idle CPU) | `Feature P0` | [Fase 2](fases/fase-02-copiloto-en-vivo-y-optimizacion-tokens.md) |
| **KB-016** | Composer en vivo: encolado de mensajes, redirección (*steering*) sin reinicio y pausa/reanudación | `Feature P0` | [Fase 2](fases/fase-02-copiloto-en-vivo-y-optimizacion-tokens.md) |
| **KB-017** | Optimizador de contexto: *Read Ledger* SHA-256, *outlines*, búsqueda nativa, *folding* y compactación | `Presupuesto / Rendimiento` | [Fase 2](fases/fase-02-copiloto-en-vivo-y-optimizacion-tokens.md) |
| **KB-018** | Feedback determinista: bus de eventos, *Change Observer* + watcher nativo y chequeos *parse-only* | `Feature P0` | [Fase 2](fases/fase-02-copiloto-en-vivo-y-optimizacion-tokens.md) |
| **KB-019** | Snapshots locales no intrusivos para `/undo`, `/redo` y `/restore` sin modificar `.git` | `Feature P0` | [Fase 2](fases/fase-02-copiloto-en-vivo-y-optimizacion-tokens.md) |

### Fase 3 — Panel Autónomo Visual y Protocolo A2A
| ID | Título | Clase | Referencia |
|---|---|---|---|
| **KB-020** | Núcleo de protocolo A2A: esquema *Agent Card*, codecs JSON-RPC 2.0 y transporte HTTP/SSE ligero | `Feature P0` | [Fase 3](fases/fase-03-panel-autonomo-y-protocolo-a2a.md) |
| **KB-021** | Cliente y Servidor A2A embebidos: delegación `SendMessage`, streaming `Task` y `artifacts` | `Feature P0` | [Fase 3](fases/fase-03-panel-autonomo-y-protocolo-a2a.md) |
| **KB-022** | Orquestador multi-agente concurrente vía A2A con control de conflictos y límites anti-bucles | `Seguridad / Privacidad` | [Fase 3](fases/fase-03-panel-autonomo-y-protocolo-a2a.md) |
| **KB-023** | Panel de Control Visual TUI (Modo Autónomo): flujos, progreso, alertas y `input_required` A2A | `Feature P0` | [Fase 3](fases/fase-03-panel-autonomo-y-protocolo-a2a.md) |
| **KB-024** | Continuidad bidireccional Panel Autónomo ↔ Modo Copiloto (*drill-down* y retorno sin pérdida) | `Feature P0` | [Fase 3](fases/fase-03-panel-autonomo-y-protocolo-a2a.md) |

### Fase 4 — Motor de Aprendizaje Proactivo y Habilidades
| ID | Título | Clase | Referencia |
|---|---|---|---|
| **KB-025** | Analizador retrospectivo de sesiones locales para detectar secuencias confusión→corrección | `Feature P0` | [Fase 4](fases/fase-04-motor-aprendizaje-proactivo-y-habilidades.md) |
| **KB-026** | Monitor continuo en vivo y filtro anti-sobreaprendizaje (recurrencia, deduplicación, conflictos) | `Feature P0` | [Fase 4](fases/fase-04-motor-aprendizaje-proactivo-y-habilidades.md) |
| **KB-027** | Generador de borradores con evidencia trazable y flujo de aprobación humana explícita | `Feature P0` | [Fase 4](fases/fase-04-motor-aprendizaje-proactivo-y-habilidades.md) |
| **KB-028** | Gestor centralizado de habilidades en terminal e indicador de habilidades activas en sesión | `Feature P0` | [Fase 4](fases/fase-04-motor-aprendizaje-proactivo-y-habilidades.md) |
| **KB-029** | Métricas evolutivas y operativas integradas en el Panel Autónomo | `Feature P0` | [Fase 4](fases/fase-04-motor-aprendizaje-proactivo-y-habilidades.md) |

### Fase 5 — Hardening, Benchmarks y Validación de Uso Real
| ID | Título | Clase | Referencia |
|---|---|---|---|
| **KB-030** | Auditoría adversarial de seguridad, credenciales, *parse-only*, A2A (`RNF-015`) y privacidad | `Seguridad / Privacidad` | [Fase 5](fases/fase-05-hardening-benchmarks-y-validacion-uso-real.md) |
| **KB-031** | Suite de verificación de presupuestos CI (`OPT-001..004`) y benchmarks pareados (`OPT-016`) | `Operación / QA` | [Fase 5](fases/fase-05-hardening-benchmarks-y-validacion-uso-real.md) |
| **KB-032** | Pruebas E2E multi-proveedor (`CA-013`), E2E A2A (`CA-014`), crash recovery y `/undo` (`CA-011`) | `Operación / QA` | [Fase 5](fases/fase-05-hardening-benchmarks-y-validacion-uso-real.md) |
| **KB-033** | Validación en uso real de `CA-001..014` y decisión Go/No-Go para Gate Release v1.0 | `Operación / QA` | [Fase 5](fases/fase-05-hardening-benchmarks-y-validacion-uso-real.md) |

### Fase 6 — Evolución e Interoperabilidad (`P1` / `P2` Post-Release)
| ID | Título | Clase | Referencia |
|---|---|---|---|
| **KB-034** | A2A federado avanzado (push notifications/webhooks y catálogo remoto extensible) | `Evolución P1 / P2` | [Fase 6](fases/fase-06-evolucion-e-interoperabilidad-p1-p2.md) |
| **KB-035** | Interoperabilidad complementaria con servidores MCP (carga diferida bajo presupuesto de tokens) | `Evolución P1 / P2` | [Fase 6](fases/fase-06-evolucion-e-interoperabilidad-p1-p2.md) |
| **KB-036** | Sidecar opcional de bajo costo para triage de logs no reconocidos y detección de bucles | `Evolución P1 / P2` | [Fase 6](fases/fase-06-evolucion-e-interoperabilidad-p1-p2.md) |
| **KB-037** | Ejecución remota segura sobre SSH (sin exponer API keys) y builds estáticos multi-arquitectura | `Evolución P1 / P2` | [Fase 6](fases/fase-06-evolucion-e-interoperabilidad-p1-p2.md) |
| **KB-038** | Paquetes de habilidades compartibles con verificación explícita de firma/confianza | `Evolución P1 / P2` | [Fase 6](fases/fase-06-evolucion-e-interoperabilidad-p1-p2.md) |
