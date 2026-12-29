# Fase 5: Hardening, Benchmarks y Validación de Uso Real

| Campo | Valor |
|---|---|
| **Objetivo** | Verificar integralmente seguridad, privacidad, presupuestos en Rust, ahorro real de tokens, protocolo A2A, multi-proveedor y los 14 criterios de aceptación de v1.0. |
| **Prerequisito (Entrada)** | `Fase 4` completada (`KB-025..029` en `Hecho`). |
| **Gate de Salida** | **Gate Release v1.0**: Auditoría sin críticos, presupuestos CI verdes, benchmarks pareados positivos y `CA-001..014` validados. |

---

## Alcance de la Fase

- **Requisitos**: `RNF-006`..`RNF-015`, `OPT-001`..`OPT-017`.
- **Criterios vinculados**: `CA-001` a `CA-014`.

---

## Tarjetas Kanban de la Fase

| ID | Título | Clase de Servicio | Requisitos / Optimizaciones | Criterios de Salida |
|---|---|---|---|---|
| **KB-030** | Auditoría adversarial de seguridad, credenciales, *parse-only*, A2A (`RNF-015`) y privacidad | `Seguridad / Privacidad` | `RNF-006..010`, `RNF-015`, `CA-012` | Informe completo de `security-privacy-auditor` con **0 hallazgos críticos** abiertos y pruebas de regresión asociadas. |
| **KB-031** | Suite de verificación de presupuestos CI (`OPT-001..004`) y benchmarks pareados (`OPT-016`) | `Operación / QA` | `RNF-014`, `OPT-001..004`, `OPT-016`, `CA-009`, `CA-010` | Mediciones reproducibles confirmando `< 5 MB`, `< 10 ms`, `< 20 MB` RSS, `0%` idle CPU y ahorro neto de tokens/turnos en batería de tareas. |
| **KB-032** | Pruebas E2E multi-proveedor (`CA-013`), E2E A2A (`CA-014`), crash recovery y `/undo` (`CA-011`) | `Operación / QA` | `RNF-012`, `CA-011`, `CA-013`, `CA-014` | Suites automatizadas E2E en verde para al menos 2 proveedores + OpenAI-compatible, flujo A2A completo con `input_required`, crash recovery y `/undo`. |
| **KB-033** | Validación en uso real de `CA-001..014` y decisión Go/No-Go para Gate Release v1.0 | `Operación / QA` | `CA-001..014` | Evidencia documentada de reducción de retrabajo, disminución de correcciones repetitivas y supervisión autónoma confiable; aprobación humana del Gate. |

---

## Gate de Salida Verificable

- [ ] `KB-030` a `KB-033` en columna `Hecho`.
- [ ] `CA-001` a `CA-014` validados con evidencia reproducible.
- [ ] Aprobación explícita del propietario humano para liberar v1.0 y abrir `Fase 6`.
