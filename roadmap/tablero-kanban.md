# Tablero Kanban Maestro — Brisa

> Reglas de flujo, límites WIP y políticas DoR/DoD en [kanban-operativo.md](kanban-operativo.md).  
> **Gate Arquitectónico superado (2026-12-29)**: `ADR-001`..`ADR-010` aprobados y PoCs verificadas. Implementación habilitada.

---

## Resumen de WIP Actual

| Columna | WIP Actual | WIP Máximo | Estado |
|---|---:|---:|---|
| **Ready / Refinado** | 0 | 4 | Vacío (Fase 3 cerrada) |
| **En Investigación (Spikes)** | 0 | 2 | Disponible |
| **En Progreso** | 0 | 2 | Disponible |
| **En Revisión / QA** | 6 | 2 | Pendiente revisión HITL por lotes (Fase 4) |
| **Bloqueado** | 0 | Alerta >48h | Limpio |
| **Hecho (Done)** | 31 | — | `KB-001`..`KB-024`, `KB-039`, `KB-040`, `KB-042`..`KB-046` |

---

## Ready / Refinado (WIP: 0/4)

| ID | Título | Fase | Clase | Referencia |
|---|---|---|---|---|
| — | *(Vacío)* | — | — | — |

---

## En Investigación (Spikes) (WIP: 0/2)

| ID | Título | Fase | Clase | Referencia |
|---|---|---|---|---|
| — | *(Vacío)* | — | — | — |

---

## En Progreso (WIP: 0/2)

| ID | Título | Fase | Clase | Referencia |
|---|---|---|---|---|
| — | *(Vacío)* | — | — | — |

---

## En Revisión / QA (WIP: 6/2 — pendiente revisión HITL por lotes)

| ID | Título | Fase | Clase | Referencia |
|---|---|---|---|---|
| **KB-025** | Analizador retrospectivo de sesiones locales para detectar secuencias confusión→corrección | Fase 4 | `Feature P0` | [Fase 4](fases/fase-04-motor-aprendizaje-proactivo-y-habilidades.md) |
| **KB-026** | Monitor continuo en vivo y filtro anti-sobreaprendizaje (recurrencia, deduplicación, conflictos) | Fase 4 | `Feature P0` | [Fase 4](fases/fase-04-motor-aprendizaje-proactivo-y-habilidades.md) |
| **KB-027** | Generador de borradores con evidencia trazable y flujo de aprobación humana explícita | Fase 4 | `Feature P0` | [Fase 4](fases/fase-04-motor-aprendizaje-proactivo-y-habilidades.md) |
| **KB-028** | Gestor centralizado de habilidades en terminal e indicador de habilidades activas en sesión | Fase 4 | `Feature P0` | [Fase 4](fases/fase-04-motor-aprendizaje-proactivo-y-habilidades.md) |
| **KB-029** | Métricas evolutivas y operativas integradas en el Panel Autónomo | Fase 4 | `Feature P0` | [Fase 4](fases/fase-04-motor-aprendizaje-proactivo-y-habilidades.md) |
| **KB-041** | Escalamiento determinístico de reglas (`RatchetEscalator` 3 niveles con HITL) y Habilidades de Verificación locales (`verify-*` `SKILL.md`) | Fase 4 | `Feature P0` | [Fase 4](fases/fase-04-motor-aprendizaje-proactivo-y-habilidades.md) |

---

## Bloqueado

| ID | Título | Motivo de Bloqueo | Referencia |
|---|---|---|---|
| — | *(Sin bloqueos)* | — | — |

---

## Hecho (Done)

| ID | Título | Fase | Fecha Cierre | Referencia |
|---|---|---|---|---|
| **KB-001** | Ejecutar `SPIKE-01`: Arquitectura Rust, workspace y presupuestos CI *(PoC Linux verificada; Windows CI en `KB-010`)* | Fase 0 | `2026-12-29` | [SPIKE-01](spikes/SPIKE-01-arquitectura-rust-y-presupuestos.md) |
| **KB-002** | Ejecutar `SPIKE-02`: Protocolo LLM multi-proveedor, caching y tokens *(PoC Linux verificada)* | Fase 0 | `2026-12-29` | [SPIKE-02](spikes/SPIKE-02-protocolo-llm-multiproveedor-y-eficiencia-tokens.md) |
| **KB-003** | Ejecutar `SPIKE-03`: TUI reactiva, colaboración en vivo y Panel Autónomo *(PoC Linux verificada; ConPTY en `KB-010`)* | Fase 0 | `2026-12-29` | [SPIKE-03](spikes/SPIKE-03-tui-terminal-colaboracion-en-vivo-y-panel.md) |
| **KB-004** | Ejecutar `SPIKE-04`: Feedback determinista, watchers nativos, sesiones y `/undo` *(PoC Linux verificada; Windows CI en `KB-010`)* | Fase 0 | `2026-12-29` | [SPIKE-04](spikes/SPIKE-04-feedback-determinista-watchers-y-undo.md) |
| **KB-005** | Ejecutar `SPIKE-05`: Motor de aprendizaje proactivo y gestión de habilidades *(PoC verificada)* | Fase 0 | `2026-12-29` | [SPIKE-05](spikes/SPIKE-05-motor-aprendizaje-proactivo-y-habilidades.md) |
| **KB-006** | Ejecutar `SPIKE-06`: Protocolo A2A, coordinación multi-agente y seguridad *(PoC Linux verificada; Named Pipes en `KB-010`)* | Fase 0 | `2026-12-29` | [SPIKE-06](spikes/SPIKE-06-protocolo-a2a-coordinacion-multiagente-y-seguridad.md) |
| **KB-007** | Ejecutar `SPIKE-07`: Prototipo UX terminal y cierre de `DP-001..016` | Fase 0 | `2026-12-29` | [SPIKE-07](spikes/SPIKE-07-prototipo-ux-terminal-y-cierre-dp.md) |
| **KB-008** | Aprobación formal de `ADR-001..008` y presupuestos base en CI | Fase 0 | `2026-12-29` | [adrs/README.md](adrs/README.md) |
| **KB-009** | Definir política de privacidad local, permisos y contrato de sesiones/habilidades | Fase 0 | `2026-12-29` | [PRIVACIDAD_Y_CONTRATO_DATOS.md](../docs/PRIVACIDAD_Y_CONTRATO_DATOS.md) |
| **KB-010** | Scaffolding workspace Rust, CI (`test`/`clippy`/`fmt`) y gates de presupuesto (`OPT-001..004`) | Fase 1 | `2026-12-29` | [Fase 1](fases/fase-01-fundaciones-rust-y-nucleo-harness.md) |
| **KB-011** | Capa multi-proveedor LLM, HTTP/TLS persistente, SSE streaming y catálogo de prompt caching | Fase 1 | `2026-12-30` | [Fase 1](fases/fase-01-fundaciones-rust-y-nucleo-harness.md) |
| **KB-012** | Núcleo mínimo de herramientas, concurrencia paralela de lecturas y modo `--plain`/one-shot | Fase 1 | `2026-12-30` | [Fase 1](fases/fase-01-fundaciones-rust-y-nucleo-harness.md) |
| **KB-013** | Sesiones persistentes *append-only* (`resume`/`fork`/`handoff`), crash recovery y `usage.jsonl` | Fase 1 | `2026-12-30` | [Fase 1](fases/fase-01-fundaciones-rust-y-nucleo-harness.md) |
| **KB-014** | Motor de seguridad base: modos de aprobación, aislamiento de API keys y anti-injection | Fase 1 | `2026-12-30` | [Fase 1](fases/fase-01-fundaciones-rust-y-nucleo-harness.md) |
| **KB-015** | Interfaz TUI reactiva de Modo Copiloto: visibilidad en vivo, 2 pestañas y resumen por turno (`0%` idle CPU) | Fase 2 | `2026-12-30` | [Fase 2](fases/fase-02-copiloto-en-vivo-y-optimizacion-tokens.md) |
| **KB-016** | Composer en vivo: encolado de mensajes, redirección (*steering*) sin reinicio y pausa/reanudación | Fase 2 | `2026-12-30` | [Fase 2](fases/fase-02-copiloto-en-vivo-y-optimizacion-tokens.md) |
| **KB-017** | Optimizador de contexto: *Read Ledger* SHA-256, *outlines*, búsqueda nativa, *folding* y compactación | Fase 2 | `2026-12-30` | [Fase 2](fases/fase-02-copiloto-en-vivo-y-optimizacion-tokens.md) |
| **KB-018** | Feedback determinista: bus de eventos, *Change Observer* + watcher nativo y chequeos *parse-only* | Fase 2 | `2026-12-30` | [Fase 2](fases/fase-02-copiloto-en-vivo-y-optimizacion-tokens.md) |
| **KB-019** | Snapshots locales no intrusivos para `/undo`, `/redo` y `/restore` sin modificar `.git` | Fase 2 | `2026-12-30` | [Fase 2](fases/fase-02-copiloto-en-vivo-y-optimizacion-tokens.md) |
| **KB-020** | Núcleo de protocolo A2A: esquema *Agent Card*, codecs JSON-RPC 2.0 y transporte HTTP/SSE ligero | Fase 3 | `2026-12-30` | [Fase 3](fases/fase-03-panel-autonomo-y-protocolo-a2a.md) |
| **KB-021** | Cliente y Servidor A2A embebidos: delegación `SendMessage`, streaming `Task` y `artifacts` | Fase 3 | `2026-12-30` | [Fase 3](fases/fase-03-panel-autonomo-y-protocolo-a2a.md) |
| **KB-022** | Orquestador multi-agente concurrente vía A2A con roles de fábrica, admisión pre-escritura y límites anti-bucles | Fase 3 | `2026-12-30` | [Fase 3](fases/fase-03-panel-autonomo-y-protocolo-a2a.md) |
| **KB-023** | Panel de Control Visual TUI (Modo Autónomo): flujos, progreso, alertas y `input_required` A2A | Fase 3 | `2026-12-30` | [Fase 3](fases/fase-03-panel-autonomo-y-protocolo-a2a.md) |
| **KB-024** | Continuidad bidireccional Panel Autónomo ↔ Modo Copiloto (*drill-down*, `/dispatch` y retorno sin pérdida) | Fase 3 | `2026-12-30` | [Fase 3](fases/fase-03-panel-autonomo-y-protocolo-a2a.md) |
| **KB-040** | Fábrica Autónoma *Verification-First*: Coordinador no codificador (`mise`/`orders`), sin verificación no hay merge, Zonas Protegidas y *Pre-Flight* `auto-land` | Fase 3 | `2026-12-30` | [Fase 3](fases/fase-03-panel-autonomo-y-protocolo-a2a.md) |
| **KB-045** | TDD Asimétrico *Two-Room* (Holdout privado en `<brisa_data_dir>`) y *Mutation-Lite* diff-scoped en Fábrica Autónoma | Fase 3 | `2026-12-30` | [Fase 3](fases/fase-03-panel-autonomo-y-protocolo-a2a.md) |
| **KB-039** | Motor HDD en Modo Copiloto: máquina de 10 estados, bloqueo pre-`DEV`, Matriz de Decisión (`Alt+M`), Crítico Adversarial y pipelining (`<= 2`) | Fase 2 | `2026-12-30` | [Fase 2](fases/fase-02-copiloto-en-vivo-y-optimizacion-tokens.md) |
| **KB-042** | Ejecutar `SPIKE-08` (PoC empírica) y borrador `ADR-011`: Motor TDD estricto anti-trampa | Fase 1 | `2026-12-30` | [SPIKE-08](spikes/SPIKE-08-motor-tdd-estricto-anti-trampa.md) |
| **KB-043** | Núcleo `brisa-core::tdd`: Typestate, bloqueo archivo/`#[cfg(test)]`, CAS `O_NOFOLLOW`, `run_tests` anti-spoofing y trampolín safe Landlock | Fase 1 | `2026-12-30` | [Fase 1](fases/fase-01-fundaciones-rust-y-nucleo-harness.md) |
| **KB-044** | Integración TDD en Modo Copiloto TUI (`/tdd`, badge de fase, `/tdd strict`, `/tdd amend`) y acople con HDD `DEV`/`BACKTRACK` | Fase 2 | `2026-12-30` | [Fase 2](fases/fase-02-copiloto-en-vivo-y-optimizacion-tokens.md) |
| **KB-046** | Transparencia continua de progreso: checklist vivo `update_steps`, enforcement `Strict`/`Advisory`, persistencia y panel `80x24+` | Fase 2 | `2026-12-30` | [Fase 2](fases/fase-02-copiloto-en-vivo-y-optimizacion-tokens.md) |

---

## Backlog Priorizado por Fase

### Fase 1 — Fundaciones Rust, Multi-Proveedor y Núcleo del Harness
| ID | Título | Clase | Referencia |
|---|---|---|---|
| — | *(Todas las tarjetas de Fase 1 en `Ready`, `En Progreso` o `Hecho`)* | — | — |

### Fase 2 — Colaboración en Vivo (Modo Copiloto) y Optimización de Tokens
| ID | Título | Clase | Referencia |
|---|---|---|---|
| — | *(Todas las tarjetas de Fase 2 completadas en Hecho)* | — | — |

### Fase 3 — Panel Autónomo Visual y Protocolo A2A
| ID | Título | Clase | Referencia |
|---|---|---|---|
| — | *(Todas las tarjetas de Fase 3 en Ready, En Progreso, En Revisión o Hecho)* | — | — |

### Fase 4 — Motor de Aprendizaje Proactivo y Habilidades
| ID | Título | Clase | Referencia |
|---|---|---|---|
| — | *(Tarjetas de Fase 4 en En Revisión / QA pendientes de aprobación HITL)* | — | — |

### Fase 5 — Hardening, Benchmarks y Validación de Uso Real
| ID | Título | Clase | Referencia |
|---|---|---|---|
| **KB-030** | Auditoría adversarial de seguridad, credenciales, *parse-only*, A2A (`RNF-015`) y privacidad | `Seguridad / Privacidad` | [Fase 5](fases/fase-05-hardening-benchmarks-y-validacion-uso-real.md) |
| **KB-031** | Suite de verificación de presupuestos CI (`OPT-001..004`) y benchmarks pareados (`OPT-016`) | `Operación / QA` | [Fase 5](fases/fase-05-hardening-benchmarks-y-validacion-uso-real.md) |
| **KB-032** | Pruebas E2E multi-proveedor (`CA-013`), E2E A2A (`CA-014`), crash recovery y `/undo` (`CA-011`) | `Operación / QA` | [Fase 5](fases/fase-05-hardening-benchmarks-y-validacion-uso-real.md) |
| **KB-033** | Validación en uso real de `CA-001..016` y decisión Go/No-Go para Gate Release v1.0 | `Operación / QA` | [Fase 5](fases/fase-05-hardening-benchmarks-y-validacion-uso-real.md) |

### Fase 6 — Evolución e Interoperabilidad (`P1` / `P2` Post-Release)
| ID | Título | Clase | Referencia |
|---|---|---|---|
| **KB-034** | A2A federado avanzado (push notifications/webhooks y catálogo remoto extensible) | `Evolución P1 / P2` | [Fase 6](fases/fase-06-evolucion-e-interoperabilidad-p1-p2.md) |
| **KB-035** | Interoperabilidad complementaria con servidores MCP (carga diferida bajo presupuesto de tokens) | `Evolución P1 / P2` | [Fase 6](fases/fase-06-evolucion-e-interoperabilidad-p1-p2.md) |
| **KB-036** | Sidecar opcional de bajo costo para triage de logs no reconocidos y detección de bucles | `Evolución P1 / P2` | [Fase 6](fases/fase-06-evolucion-e-interoperabilidad-p1-p2.md) |
| **KB-037** | Ejecución remota segura sobre SSH (sin exponer API keys) y builds estáticos multi-arquitectura | `Evolución P1 / P2` | [Fase 6](fases/fase-06-evolucion-e-interoperabilidad-p1-p2.md) |
| **KB-038** | Paquetes de habilidades compartibles con verificación explícita de firma/confianza | `Evolución P1 / P2` | [Fase 6](fases/fase-06-evolucion-e-interoperabilidad-p1-p2.md) |
