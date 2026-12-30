# Fase 5: Hardening, Benchmarks y Validación de Uso Real

| Campo | Valor |
|---|---|
| **Objetivo** | Verificar integralmente seguridad, privacidad, presupuestos en Rust, ahorro real de tokens, protocolo A2A, multi-proveedor y los 17 criterios de aceptación de v1.0. |
| **Prerequisito (Entrada)** | `Fase 4` completada (`KB-025..029`, `KB-041` en `Hecho`). |
| **Gate de Salida** | **Gate Release v1.0**: Auditoría sin críticos, presupuestos CI verdes, benchmarks pareados positivos y `CA-001..017` validados. |

---

## Alcance de la Fase

- **Requisitos**: `RNF-006`..`RNF-015`, `OPT-001`..`OPT-017`.
- **Criterios vinculados**: `CA-001` a `CA-017`.

---

## Tarjetas Kanban de la Fase

| ID | Título | Clase de Servicio | Requisitos / Optimizaciones | Criterios de Salida |
|---|---|---|---|---|
| **KB-030** | Auditoría adversarial de seguridad, credenciales, *parse-only*, A2A (`RNF-015`), Zonas Protegidas y privacidad | `Seguridad / Privacidad` | `RNF-006..010`, `RNF-015`, `CA-012`, `CA-015`, `CA-016`, `CA-017` | Informe completo de `security-privacy-auditor` (incluyendo `WriteGatePolicy`, `ProtectedZonesPolicy`, `PreFlightGate` de `auto-land`, *pinning* SHA-256 de `verify-*` y motor TDD `V1..V7` / `O_NOFOLLOW`) con **0 hallazgos críticos** abiertos y pruebas de regresión asociadas. |
| **KB-031** | Suite de verificación de presupuestos CI (`OPT-001..004`) y benchmarks pareados (`OPT-016`) | `Operación / QA` | `RNF-014`, `OPT-001..004`, `OPT-016`, `CA-009`, `CA-010` | Mediciones reproducibles confirmando `< 5 MB`, `< 10 ms`, `< 20 MB` RSS, `0%` idle CPU y ahorro neto de tokens/turnos en batería de tareas. |
| **KB-032** | Pruebas E2E multi-proveedor (`CA-013`), E2E A2A (`CA-014`), HDD (`CA-015`), Fábrica 5 etapas (`CA-016`), TDD anti-trampa (`CA-017`), crash recovery y `/undo` (`CA-011`) | `Operación / QA` | `RNF-012`, `CA-011`, `CA-013`, `CA-014`, `CA-015`, `CA-016`, `CA-017` | Suites automatizadas E2E en verde para al menos 2 proveedores + OpenAI-compatible, flujo A2A completo con `input_required`, ciclo HDD completo, fábrica autónoma de 5 etapas, suite adversarial TDD (`V1..V7`), crash recovery y `/undo`. |
| **KB-033** | Validación en uso real de `CA-001..017` y decisión Go/No-Go para Gate Release v1.0 | `Operación / QA` | `CA-001..017` | Evidencia documentada de reducción de retrabajo, disminución de correcciones repetitivas y supervisión autónoma confiable; aprobación humana del Gate. |

---

## Gate de Salida Verificable

- [ ] `KB-030` a `KB-033` en columna `Hecho`.
- [ ] `CA-001` a `CA-017` validados con evidencia reproducible.
- [ ] Aprobación explícita del propietario humano para liberar v1.0 y abrir `Fase 6`.
