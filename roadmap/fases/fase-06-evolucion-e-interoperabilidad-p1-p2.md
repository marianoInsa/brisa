# Fase 6: Evolución e Interoperabilidad (`P1` / `P2` Post-Release)

| Campo | Valor |
|---|---|
| **Objetivo** | Expandir capacidades de interoperabilidad y escala tras validar la v1.0 en uso real, preservando los presupuestos estrictos de rendimiento y seguridad. |
| **Prerequisito (Entrada)** | **Gate Release v1.0** aprobado (`Fase 5` completada y `CA-001..016` validados). |
| **Gate de Salida** | Cada capacidad `P1`/`P2` se entrega de forma incremental sin degradar `OPT-001..004`. |

---

## Alcance de la Fase

- Capacidades de evolución post-v1.0 priorizadas según aprendizaje real de uso, manteniendo opcionalidad en compilación/configuración para no inflar el binario base.

---

## Tarjetas Kanban de la Fase

| ID | Título | Clase de Servicio | Foco | Criterios de Salida |
|---|---|---|---|---|
| **KB-034** | A2A federado avanzado (push notifications/webhooks, integraciones remotas `auto-land` y catálogo extensible) | `Evolución P1 / P2` | `RF-026..030`, `DP-016`, `DP-019` | Soporte opcional de *push notifications* A2A, integraciones API/webhooks remotas para fábrica autónoma y registro federado con rotación segura de tokens. |
| **KB-035** | Interoperabilidad complementaria con servidores MCP (carga diferida bajo presupuesto de tokens) | `Evolución P1 / P2` | `OPT-006` | Puente MCP stdio/HTTP con descubrimiento bajo demanda dentro de presupuesto acotado de contexto. |
| **KB-036** | Sidecar opcional de bajo costo para triage de logs no reconocidos y detección de bucles | `Evolución P1 / P2` | `OPT-008`, `OPT-011` | Modo opcional (`--sidecar`) no bloqueante que cita evidencia literal verificada en logs extensos. |
| **KB-037** | Ejecución remota segura sobre SSH (sin exponer API keys) y builds estáticos multi-arquitectura | `Evolución P1 / P2` | `RNF-008`, `RNF-011` | Túnel de inferencia por SSH manteniendo credenciales solo en la máquina local + binarios estáticos Linux `x86_64`/`aarch64`. |
| **KB-038** | Paquetes de habilidades compartibles con verificación explícita de firma/confianza | `Evolución P1 / P2` | `RF-013`, `RF-014` | Importación/exportación de paquetes de habilidades entre equipos con aprobación explícita de cambios. |
