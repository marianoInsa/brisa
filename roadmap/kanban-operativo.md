# Marco Operativo Kanban — Brisa

Este documento define las reglas del sistema **Kanban** para ejecutar el proyecto con **1 desarrollador asistido por agentes de código**, asegurando flujo continuo, cero decisiones improvisadas y cumplimiento estricto de presupuestos de ingeniería en Rust.

---

## 1. Principio Rector del Flujo

El cuello de botella real en un equipo de **1 persona + agentes de código** no es la velocidad de escritura de código ni de investigación, sino la **capacidad humana de revisión, toma de decisiones de diseño y validación QA**. Por ello, los límites WIP protegen la revisión humana y evitan acumular trabajo semi-terminado.

---

## 2. Columnas del Tablero y Límites WIP

| Columna | WIP Máx. | Propósito | Quién jala/mueve |
|---|---:|---|---|
| **Backlog** | Sin límite | Trabajo futuro priorizado por Fase (`Fase 0` a `Fase 6`). | Humano |
| **Ready / Refinado** | **4** | Tarjetas con alcance claro, IDs `RF/RNF/OPT/CA` vinculados y criterios de salida listos. | Humano |
| **En Investigación (Spikes)** | **2** | Spikes *time-boxed* en ejecución (permite paralelismo con agentes mientras el humano revisa). | Agente / Humano |
| **En Progreso** | **2** | Implementación activa. Máximo 2 frentes desacoplados para evitar conflictos y fatiga de revisión. | Agente / Humano |
| **En Revisión / QA** | **2** | Revisión humana, auditoría de seguridad/privacidad, presupuestos CI y pruebas. | Humano |
| **Bloqueado** | Alerta >48h | Ítems detenidos por una decisión `DP-*` abierta, dependencia externa o falla sin resolver. | Humano |
| **Hecho (Done)** | Sin límite | Trabajo verificado contra DoD y aprobado por el humano. | Humano |

> **Regla de oro de Pull**: si `En Revisión / QA` alcanza `2/2`, **no se jala ninguna tarjeta nueva a `En Progreso`** hasta liberar al menos un espacio en revisión.

---

## 3. Clases de Servicio

| Clase de Servicio | Prioridad de Paso | Cuándo se usa |
|---|---|---|
| **Seguridad / Privacidad** | Máxima (Expedite) | Cualquier brecha o riesgo en credenciales (`RNF-008`), chequeos *parse-only* (`RNF-009`), protocolo A2A (`RNF-015`) o privacidad local (`RNF-006`). |
| **Presupuesto / Rendimiento** | Alta | Desvíos respecto a `OPT-001..004` (tamaño binario, arranque, RSS, 0% idle CPU). |
| **Spike** | Alta (Time-boxed) | Investigación previa a elegir crates, protocolos o cerrar `DP-*`. Tiene límite de tiempo estricto. |
| **Feature P0** | Estándar Alta | Capacidades esenciales de v1.0 (`CA-001..014`). |
| **Operación / QA** | Estándar Alta | CI, benchmarks pareados, pruebas E2E/PTY y hardening. |
| **Evolución P1 / P2** | Estándar | Solo entra tras superar el Gate Release v1.0 de Fase 5. |

---

## 4. Modelo de Colaboración: Desarrollador Único + Agentes de Código

| Responsabilidad | Desarrollador (Humano) | Agentes de Código |
|---|---|---|
| **Definición y Priorización** | Refina `Ready`, prioriza `Backlog` y cierra `DP-001..016`. | Proponen desgloses y detectan ambigüedades contra `REQUISITOS_Y_PRESUPUESTOS.md`. |
| **Spikes e Investigación** | Define pesos de evaluación y aprueba `ADR-001..008`. | Comparan alternativas, construyen PoCs mínimas y redactan borradores. |
| **Implementación** | Aprueba diseño acotado y revisa diffs críticos. | Implementan tarjetas `KB-XXX` en entregas pequeñas con tests. |
| **QA y Cierre** | Ejecuta revisión final y mueve a `Hecho`. | Ejecutan `cargo test`, `clippy`, gates de presupuesto y auditorías. |

> Ninguna tarjeta pasa a `Hecho` únicamente por reporte de un agente; siempre requiere evidencia verificable de pruebas y aprobación humana.

---

## 5. Políticas Explícitas (DoR, DoD y Gates)

### Definition of Ready (DoR)
- **Para Spikes (`SPIKE-XX`)**: pregunta de decisión clara, requisitos vinculados, al menos 3 alternativas a comparar, criterios ponderados definidos y *time-box* asignado.
- **Para Implementación (`KB-XXX`)**: ADRs relacionados en estado `Aprobado`, decisiones `DP-*` bloqueantes cerradas, requisitos exactos listados y criterios de salida verificables.

### Definition of Done (DoD)
- **Para Spikes**: matriz comparativa completada, PoC mínima ejecutada con evidencia, borrador de `ADR-XXX` creado y aprobado por el humano.
- **Para Implementación**: código revisado, criterios de salida cumplidos, `cargo test` y `cargo clippy` en verde, presupuestos `OPT-001..004` sin regresiones, revisión de `security-privacy-auditor` cuando aplique y documentación actualizada.

### Gates Obligatorios entre Fases
1. **Gate Arquitectónico (`Fase 0` → `Fase 1`)**: prohibido mover tarjetas de `Fase 1` o posteriores a `En Progreso` mientras no estén cerrados `SPIKE-01` a `SPIKE-07`, aprobados `ADR-001` a `ADR-008` y cerradas las decisiones `DP-*` críticas del MVP.
2. **Gate Release v1.0 (`Fase 5` → `Fase 6`)**: prohibido invertir desarrollo en capacidades `P1`/`P2` sin haber validado `CA-001` a `CA-014` y superado la auditoría integral de seguridad y benchmarks de `Fase 5`.

---

## 6. Cadencias y Métricas de Flujo

- **Revisión periódica de tablero**: revisar ítems en `Bloqueado`, envejecimiento de tarjetas, balance de `Ready` y cumplimiento de Gates.
- **Métricas a registrar**:
  - **Lead Time**: tiempo desde que una tarjeta entra a `Ready` hasta `Hecho`.
  - **Cycle Time**: tiempo desde `En Investigación` / `En Progreso` hasta `Hecho`.
  - **Throughput**: tarjetas completadas por semana.
  - **Tasa de bloqueo**: porcentaje de tarjetas que pasan por `Bloqueado` y causa raíz (`DP-*` abierta o regresión de presupuesto).
