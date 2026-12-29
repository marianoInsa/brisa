# Fase 3: Panel Autónomo Visual y Protocolo A2A

| Campo | Valor |
|---|---|
| **Objetivo** | Construir el Pilar 3 (Panel de Control Visual en Terminal) y la infraestructura nativa del protocolo **A2A (Agent2Agent v1.0+)** para que múltiples agentes trabajen y se coordinen de forma segura. |
| **Prerequisito (Entrada)** | `Fase 2` completada (`KB-015..019` en `Hecho`). |
| **Gate de Salida** | Múltiples agentes colaboran vía A2A, reportan progreso y estados (`input_required`, bloqueos, bucles) en el Panel TUI y permiten *drill-down* instantáneo a Modo Copiloto. |

---

## Alcance de la Fase

- **Requisitos**: `RF-016`..`RF-020`, `RF-026`..`RF-030`, `RNF-001`, `RNF-004`, `RNF-005`, `RNF-015`.
- **Optimizaciones / Presupuestos**: `OPT-017`.
- **Criterios vinculados**: `CA-007`, `CA-008`, `CA-014`.

---

## Tarjetas Kanban de la Fase

| ID | Título | Clase de Servicio | Requisitos / Optimizaciones | Criterios de Salida |
|---|---|---|---|---|
| **KB-020** | Núcleo de protocolo A2A: esquema *Agent Card*, codecs JSON-RPC 2.0 y transporte HTTP/SSE ligero | `Feature P0` | `RF-026`, `OPT-017`, `CA-014` | Lectura y publicación de `/.well-known/agent-card.json` (`supportedInterfaces`, `capabilities`), codecs JSON-RPC 2.0 reutilizando pila HTTP/SSE. |
| **KB-021** | Cliente y Servidor A2A embebidos: delegación `SendMessage`, streaming `Task` y `artifacts` | `Feature P0` | `RF-027`, `RF-028`, `RNF-015`, `CA-014` | Delegación y recepción de tareas A2A con streaming SSE de estados (`submitted`, `working`, `input_required`, `auth_required`, `completed`, `failed`) y `artifacts`. |
| **KB-022** | Orquestador multi-agente concurrente vía A2A con control de conflictos y límites anti-bucles | `Seguridad / Privacidad` | `RF-030`, `RNF-015` | Coordinación de tareas paralelas sin colisiones de archivos, profundidad máxima anti-bucles, anti-SSRF, auth verificada y revisión `security-privacy-auditor`. |
| **KB-023** | Panel de Control Visual TUI (Modo Autónomo): flujos, progreso, alertas y `input_required` A2A | `Feature P0` | `RF-016..019`, `RF-029`, `RNF-005`, `CA-007` | Vista panorámica de flujos activos/pausados/bloqueados, resaltado de bloqueos/bucles/`input_required` y notificaciones discretas en `80x24+`. |
| **KB-024** | Continuidad bidireccional Panel Autónomo ↔ Modo Copiloto (*drill-down* y retorno sin pérdida) | `Feature P0` | `RF-020`, `RF-029`, `RNF-001`, `RNF-004`, `CA-008` | Salto directo desde cualquier alerta/flujo (local o A2A) a Modo Copiloto para responder/redirigir y retorno al Panel sin perder contexto. |

---

## Riesgos de la Fase y Mitigación

- **Riesgo**: Bucles de delegación infinita o SSRF al descubrir Agent Cards remotas. **Mitigación**: validación estricta de URLs/IPs privadas, autenticación obligatoria y contador de profundidad en `KB-022`.
- **Riesgo**: Saturación visual del Panel en terminales `80x24`. **Mitigación**: respetar las vistas aprobadas en `SPIKE-07` y priorizar excepciones críticas sobre detalle secundario.
