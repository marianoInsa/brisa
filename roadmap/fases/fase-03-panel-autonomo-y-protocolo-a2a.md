# Fase 3: Panel Autónomo Visual y Protocolo A2A

| Campo | Valor |
|---|---|
| **Objetivo** | Construir el Pilar 3 (Panel de Control Visual en Terminal) y la infraestructura nativa del protocolo **A2A (Agent2Agent v1.0+)** para que múltiples agentes trabajen y se coordinen de forma segura. |
| **Prerequisito (Entrada)** | `Fase 2` completada (`KB-015..019` en `Hecho`). |
| **Gate de Salida** | Múltiples agentes colaboran vía A2A, reportan progreso y estados (`input_required`, bloqueos, bucles) en el Panel TUI y permiten *drill-down* instantáneo a Modo Copiloto. |

---

## Alcance de la Fase

- **Requisitos**: `RF-016`..`RF-020`, `RF-026`..`RF-030`, `RF-034`, `RF-035`, `RF-038`, `RF-040`, `RNF-001`, `RNF-004`, `RNF-005`, `RNF-015`.
- **Optimizaciones / Presupuestos**: `OPT-017`.
- **Criterios vinculados**: `CA-007`, `CA-008`, `CA-014`, `CA-016`, `CA-017`.

---

## Tarjetas Kanban de la Fase

| ID | Título | Clase de Servicio | Requisitos / Optimizaciones | Criterios de Salida |
|---|---|---|---|---|
| **KB-020** | Núcleo de protocolo A2A: esquema *Agent Card*, codecs JSON-RPC 2.0 y transporte HTTP/SSE ligero | `Feature P0` | `RF-026`, `OPT-017`, `CA-014` | Lectura y publicación de `/.well-known/agent-card.json` (`supportedInterfaces`, `capabilities`), codecs JSON-RPC 2.0 reutilizando pila HTTP/SSE. |
| **KB-021** | Cliente y Servidor A2A embebidos: delegación `SendMessage`, streaming `Task` y `artifacts` | `Feature P0` | `RF-027`, `RF-028`, `RNF-015`, `CA-014` | Delegación y recepción de tareas A2A con streaming SSE de estados (`submitted`, `working`, `input_required`, `auth_required`, `completed`, `failed`) y `artifacts`. |
| **KB-022** | Orquestador multi-agente concurrente vía A2A con roles de fábrica, admisión pre-escritura y límites anti-bucles | `Seguridad / Privacidad` | `RF-030`, `RF-034`, `RNF-015` | `FactoryRole` en `AgentCard` (Coordinador sin escritura), modo adaptativo `Explain`/`Critique` en `explorer`, `PreWriteAdmissionGate`, `EvidenceArtifact` compacto (`OPT-017`) vinculado a `HEAD`, profundidad máxima anti-bucles, anti-SSRF, auth verificada y revisión `security-privacy-auditor`. |
| **KB-023** | Panel de Control Visual TUI (Modo Autónomo): tablero 5 etapas, tokens/cuotas protagonistas y feed en vivo secundario | `Feature P0` | `RF-016..019`, `RF-029`, `RF-035`, `RF-038`, `RNF-005`, `CA-007`, `CA-016` | Jerarquía invertida (`DP-021`): dashboard de 5 etapas + Tarjeta de Evidencia + bloque destacado de tokens/cuotas como protagonista, feed en vivo secundario de comandos/archivos (`f` filtra al *worker*) y alertas `input_required`/Zonas Protegidas en `80x24+`. |
| **KB-024** | Continuidad bidireccional Panel Autónomo ↔ Modo Copiloto (*drill-down*, `/dispatch` y retorno sin pérdida) | `Feature P0` | `RF-020`, `RF-029`, `RF-038`, `RNF-001`, `RNF-004`, `CA-008` | Conmutación `Ctrl+P`/`Alt+1..2` entre las 2 pestañas, promoción `/dispatch` desde `DESIGN`, *drill-down* (`Enter`/`Ctrl+A`) a Copiloto y retorno sin perder contexto. |
| **KB-040** | Fábrica Autónoma *Verification-First*: Coordinador no codificador (`mise`/`orders`), sin verificación no hay merge, Zonas Protegidas y *Pre-Flight* `auto-land` | `Seguridad / Privacidad` | `RF-034`, `RF-035`, `RF-038`, `CA-016` | Snapshot `mise.json` → `orders-next.json` → `orders.json`, composición por `schedule:` declarativo, adaptadores de *backlog*, *router* de *playbooks* (`bug-fix`/`hillclimb`/`babysit`/`shipping`), bloqueo de `InDev -> Merged` sin `EvidenceArtifact` del `HEAD` exacto, desvío de Zonas Protegidas, protocolo `babysit` sin `rebase`/`force-push` con defensa anti-*prompt-injection* en comentarios, *Pre-Flight* (`Shift+S`) para `auto-land`, *Circuit Breaker* y revisión obligatoria de `security-privacy-auditor` (`ADR-010`). |
| **KB-045** | TDD Asimétrico *Two-Room* (Holdout privado en `<brisa_data_dir>`) y *Mutation-Lite* diff-scoped en Fábrica Autónoma | `Seguridad / Privacidad` | `RF-040`, `CA-017` | Rol `test-author` + tests Holdout privados en `<brisa_data_dir>` (invisibles a `implementer`), ejecución por `verifier` en copia efímera, motor *Mutation-Lite* (`3–5` mutaciones deterministas sobre diff `GREEN`), bloqueo de `Esperando Decisión` / `auto-land` ante mutante sobreviviente y revisión `security-privacy-auditor` (`DP-024`, `ADR-011`). |

---

## Riesgos de la Fase y Mitigación

- **Riesgo**: Bucles de delegación infinita o SSRF al descubrir Agent Cards remotas. **Mitigación**: validación estricta de URLs/IPs privadas, autenticación obligatoria y contador de profundidad en `KB-022`.
- **Riesgo**: Saturación visual del Panel en terminales `80x24`. **Mitigación**: respetar las vistas aprobadas en `SPIKE-07` y priorizar excepciones críticas sobre detalle secundario.
