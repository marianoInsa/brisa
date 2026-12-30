# Fase 0: Descubrimiento, Spikes y Decisiones de Diseño

| Campo | Valor |
|---|---|
| **Objetivo** | Resolver toda incertidumbre arquitectónica, de rendimiento en Rust, UX en terminal, protocolo A2A y aprendizaje antes de escribir código de producción. |
| **Prerequisito (Entrada)** | Visión [PLAN.md](../../PLAN.md), especificación [REQUISITOS_Y_PRESUPUESTOS.md](../../docs/REQUISITOS_Y_PRESUPUESTOS.md) y marco [Kanban](../kanban-operativo.md) activos. |
| **Gate de Salida** | **Gate Arquitectónico**: `SPIKE-01..07` cerrados, `ADR-001..008` aprobados y decisiones `DP-*` Pre-Gate cerradas. |

---

## Alcance de la Fase

- **Decisiones Pendientes**: `DP-001` a `DP-016` ([decisiones-pendientes.md](../decisiones-pendientes.md)).
- **Requisitos cubiertos**: `RNF-006` (política de privacidad local), más todos los requisitos que motivan los spikes (`OPT-001..017`, `RF-001..030`, `RNF-001..015`).

---

## Tarjetas Kanban de la Fase

| ID | Título | Clase de Servicio | Vínculos | Criterios de Salida |
|---|---|---|---|---|
| **KB-001** | Ejecutar `SPIKE-01`: Arquitectura Rust, workspace y presupuestos CI | `Spike` | [SPIKE-01](../spikes/SPIKE-01-arquitectura-rust-y-presupuestos.md) | 3 alternativas evaluadas, PoC midiendo binario `< 5 MB`, arranque `< 10 ms`, RSS `< 20 MB`, `0%` idle CPU y borrador `ADR-001`. |
| **KB-002** | Ejecutar `SPIKE-02`: Protocolo LLM multi-proveedor, caching y tokens | `Spike` | [SPIKE-02](../spikes/SPIKE-02-protocolo-llm-multiproveedor-y-eficiencia-tokens.md) | Diseño canónico multi-proveedor, PoC con mocks SSE demostrando estabilidad de prefijo cacheable y borrador `ADR-002`. |
| **KB-003** | Ejecutar `SPIKE-03`: TUI reactiva, colaboración en vivo y Panel Autónomo | `Spike` | [SPIKE-03](../spikes/SPIKE-03-tui-terminal-colaboracion-en-vivo-y-panel.md) | PoC TUI en `80x24` con composer no bloqueante, `0%` CPU en reposo, modo `--plain` y borrador `ADR-003`. |
| **KB-004** | Ejecutar `SPIKE-04`: Feedback determinista, watchers nativos, sesiones y `/undo` | `Spike` | [SPIKE-04](../spikes/SPIKE-04-feedback-determinista-watchers-y-undo.md) | PoC de chequeo *parse-only*, *stale read* y `/undo` sin alterar `.git`, más borrador `ADR-004`. |
| **KB-005** | Ejecutar `SPIKE-05`: Motor de aprendizaje proactivo y gestión de habilidades | `Spike` | [SPIKE-05](../spikes/SPIKE-05-motor-aprendizaje-proactivo-y-habilidades.md) | PoC sobre trazas sintéticas validando 0 propuestas en correcciones únicas y borrador `ADR-005`. |
| **KB-006** | Ejecutar `SPIKE-06`: Protocolo A2A, coordinación multi-agente y seguridad | `Spike` / `Seguridad / Privacidad` | [SPIKE-06](../spikes/SPIKE-06-protocolo-a2a-coordinacion-multiagente-y-seguridad.md) | PoC Agent Card + JSON-RPC + SSE (`input_required`), pruebas negativas SSRF/auth y borradores `ADR-006`, `ADR-007`. |
| **KB-007** | Ejecutar `SPIKE-07`: Prototipo UX terminal y cierre de `DP-001..016` | `Spike` | [SPIKE-07](../spikes/SPIKE-07-prototipo-ux-terminal-y-cierre-dp.md) | Mockups `80x24` validados por humano, `DP-*` Pre-Gate cerradas y borrador `ADR-008`. |
| **KB-008** | Aprobación formal de `ADR-001..008` y presupuestos base en CI | `Operación / QA` | [adrs/README.md](../adrs/README.md) | Los 8 ADRs en estado `Aprobado` y umbrales de CI fijados. |
| **KB-009** | Definir política de privacidad local, permisos y contrato de sesiones/habilidades | `Seguridad / Privacidad` | `RNF-006`, `DP-013` | Documento de política local, permisos de archivos (`0600`) y reglas de saneado de secretos listos para `Fase 1`. |

---

## Riesgos de la Fase y Mitigación

- **Riesgo**: *Analysis paralysis* en PoCs de Rust. **Mitigación**: respetar estrictamente el *time-box* de 1–3 días por spike y prototipos desechables acotados.
- **Riesgo**: Iniciar código sin cerrar `DP-001`, `DP-002`, `DP-015`, `DP-016`. **Mitigación**: `KB-007` y `KB-008` bloquean la transición a `Fase 1`.

## Gate de Salida Verificable

- [x] `KB-001` a `KB-009` en columna `Hecho`.
- [x] `ADR-001` a `ADR-008` en estado `Aprobado`.
- [x] Decisiones `DP-*` marcadas como `Pre-Gate Arquitectónico` cerradas.
