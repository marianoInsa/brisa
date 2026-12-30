# Roadmap de Ejecución — Brisa

Este directorio contiene la planificación por fases bajo el framework **Kanban** para diseñar, construir y validar **Brisa**, tomando como base [PLAN.md](../PLAN.md) y su especificación trazable [docs/REQUISITOS_Y_PRESUPUESTOS.md](../docs/REQUISITOS_Y_PRESUPUESTOS.md).

> **Principio de diseño del roadmap**: ningún crate, arquitectura de concurrencia o formato de persistencia se asume por adelantado. Toda decisión técnica clave pasa primero por **Spikes de Investigación** en `Fase 0` hasta aprobar los `ADR-001` a `ADR-008`.

---

## Restricciones Rectoras del Proyecto

1. **Presupuestos duros en Rust (`OPT-001..004`)**: binario *release stripped* `< 5 MB` (meta `< 3 MB`), arranque `< 10 ms`, RSS en reposo `< 20 MB` y `0%` CPU en reposo.
2. **Eficiencia en tokens y feedback determinista (`OPT-005..012`)**: serialización estable para *prompt caching*, núcleo mínimo de herramientas, *Read Ledger* SHA-256, plegado de salidas y chequeos *parse-only* acotados.
3. **Control humano continuo (`RF-001..008`, `RF-013`, `RNF-002`)**: redirección en vivo sin reinicio, pausa/reanudación exacta, aprobación explícita para toda habilidad aprendida y prevención de sobreaprendizaje.
4. **Multi-proveedor e interoperabilidad A2A (`RF-025..030`, `RNF-015`)**: abstracción limpia entre proveedores LLM y coordinación nativa vía **Agent2Agent (A2A v1.0+)** con seguridad y control de bucles.
5. **Privacidad y seguridad local (`RNF-006..010`)**: sesiones, métricas y habilidades 100% locales; aislamiento estricto de credenciales y aprobaciones explícitas.

---

## Mapa de Fases y Gates

```mermaid
flowchart LR
    F0["Fase 0: Descubrimiento,\nSpikes 01..07 y Cierre DP"]
    G1{"Gate Arquitectónico:\nADRs 001..008 + DP MVP"}
    F1["Fase 1: Fundaciones Rust,\nMulti-Proveedor y Seguridad"]
    F2["Fase 2: Modo Copiloto Vivo,\nCaching y Feedback Determinista"]
    F3["Fase 3: Panel Autónomo TUI\ny Protocolo A2A"]
    F4["Fase 4: Motor de Aprendizaje\nProactivo y Habilidades"]
    F5["Fase 5: Hardening, Benchmarks\ny Validación Uso Real"]
    G2{"Gate Release v1.0:\nCA-001..017 + Presupuestos CI"}
    F6["Fase 6: Evolución\ne Interoperabilidad (P1/P2)"]

    F0 --> G1 --> F1 --> F2 --> F3 --> F4 --> F5 --> G2 --> F6
```

---

## Índice de Documentación del Roadmap

### Gobernanza y Tablero Kanban
| Documento | Propósito |
|---|---|
| [kanban-operativo.md](kanban-operativo.md) | Columnas, límites WIP para 1 dev + agentes, clases de servicio, DoR/DoD y Gates |
| [tablero-kanban.md](tablero-kanban.md) | Tablero vivo con todas las tarjetas (`KB-001` a `KB-045`) |
| [decisiones-pendientes.md](decisiones-pendientes.md) | Registro y cierre de `DP-001` a `DP-024` |
| [trazabilidad-requisitos.md](trazabilidad-requisitos.md) | Cobertura 100% de `RF-001..040`, `RNF-001..015`, `OPT-001..017` y `CA-001..017` |
| [adrs/README.md](adrs/README.md) | Índice de *Architecture Decision Records* (`ADR-001` a `ADR-011`) |

### Spikes de Investigación (`Fase 0`)
| Documento | Pregunta central | ADRs |
|---|---|---|
| [spikes/README.md](spikes/README.md) | Orden de ejecución, oleadas (`WIP = 2`) y criterios transversales | `ADR-001..008` |
| [SPIKE-01](spikes/SPIKE-01-arquitectura-rust-y-presupuestos.md) | Estructura workspace Rust, runtime async, HTTP/TLS y presupuestos (`OPT-001..004`) | `ADR-001` |
| [SPIKE-02](spikes/SPIKE-02-protocolo-llm-multiproveedor-y-eficiencia-tokens.md) | Capa multi-proveedor LLM, caching determinista, Read Ledger y compactación | `ADR-002` |
| [SPIKE-03](spikes/SPIKE-03-tui-terminal-colaboracion-en-vivo-y-panel.md) | Motor TUI reactivo, composer en vivo, Panel Autónomo y modo `--plain` | `ADR-003` |
| [SPIKE-04](spikes/SPIKE-04-feedback-determinista-watchers-y-undo.md) | Bus de eventos, watchers nativos, chequeos *parse-only*, sesiones y `/undo` | `ADR-004` |
| [SPIKE-05](spikes/SPIKE-05-motor-aprendizaje-proactivo-y-habilidades.md) | Detección confusión→corrección, anti-sobreaprendizaje y formato de habilidades | `ADR-005` |
| [SPIKE-06](spikes/SPIKE-06-protocolo-a2a-coordinacion-multiagente-y-seguridad.md) | Protocolo A2A v1.0+, coordinación multi-agente y seguridad integral | `ADR-006`, `ADR-007` |
| [SPIKE-07](spikes/SPIKE-07-prototipo-ux-terminal-y-cierre-dp.md) | Prototipo UX terminal y cierre de `DP-001..016` | `ADR-008` + `DP-*` |
| [SPIKE-08](spikes/SPIKE-08-motor-tdd-estricto-anti-trampa.md) | Motor TDD estricto anti-trampa (Post-Gate) | `ADR-011` + `DP-022..024` |

### Fases de Ejecución
| Fase | Documento | Foco principal |
|---|---|---|
| **Fase 0** | [fase-00-descubrimiento-y-spikes.md](fases/fase-00-descubrimiento-y-spikes.md) | Spikes técnicos/UX, `ADR-001..008`, privacidad local y cierre `DP-*` |
| **Fase 1** | [fase-01-fundaciones-rust-y-nucleo-harness.md](fases/fase-01-fundaciones-rust-y-nucleo-harness.md) | Workspace Rust, CI presupuestos, multi-proveedor, tools core, sesiones y seguridad |
| **Fase 2** | [fase-02-copiloto-en-vivo-y-optimizacion-tokens.md](fases/fase-02-copiloto-en-vivo-y-optimizacion-tokens.md) | Modo Copiloto TUI, redirección/pausa, optimización de contexto, feedback y `/undo` |
| **Fase 3** | [fase-03-panel-autonomo-y-protocolo-a2a.md](fases/fase-03-panel-autonomo-y-protocolo-a2a.md) | Protocolo A2A (Cliente/Servidor), coordinación concurrente, Panel TUI y drill-down |
| **Fase 4** | [fase-04-motor-aprendizaje-proactivo-y-habilidades.md](fases/fase-04-motor-aprendizaje-proactivo-y-habilidades.md) | Análisis retrospectivo/vivo, borradores, aprobación explícita, gestor y métricas |
| **Fase 5** | [fase-05-hardening-benchmarks-y-validacion-uso-real.md](fases/fase-05-hardening-benchmarks-y-validacion-uso-real.md) | Auditoría seguridad/A2A, benchmarks pareados, E2E y validación `CA-001..017` |
| **Fase 6** | [fase-06-evolucion-e-interoperabilidad-p1-p2.md](fases/fase-06-evolucion-e-interoperabilidad-p1-p2.md) | A2A federado, MCP, sidecar opcional, SSH remoto y plugins de habilidades |

### Plantillas
- [plantilla-spike.md](plantillas/plantilla-spike.md)
- [plantilla-adr.md](plantillas/plantilla-adr.md)

---

## Cómo Arrancar Hoy

1. Abrir [tablero-kanban.md](tablero-kanban.md) y verificar los ítems en `Ready / Refinado`.
2. Mover **`KB-001` (`SPIKE-01`)** y **`KB-007` (`SPIKE-07`)** a `En Investigación (Spikes)` (respetando `WIP = 2`).
3. Delegar a `architect-researcher` y `terminal-ux-specialist` usando el contrato de [.agents/README.md](../.agents/README.md), registrar hallazgos y emitir borradores de `ADR-001` y `ADR-008` + cierre de `DP-*` bloqueantes.
4. Completar el resto de los spikes hasta superar el **Gate Arquitectónico** antes de crear `Cargo.toml` en `Fase 1`.
