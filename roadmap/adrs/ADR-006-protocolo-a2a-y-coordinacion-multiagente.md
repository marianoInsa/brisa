# ADR-006: Protocolo A2A v1.0+, Transporte Dual y Coordinación Multi-Agente

| Campo | Valor |
|---|---|
| **ID** | `ADR-006` |
| **Fecha** | `2026-12-29` |
| **Estado** | `Aprobado` |
| **Spike origen** | `SPIKE-06` (`KB-006`) |
| **Aprobado por** | `Propietario (HITL)` |

---

## 1. Contexto y Requisitos

Brisa necesita descubrir, delegar y coordinar múltiples agentes heterogéneos mediante el protocolo estándar **Agent2Agent (A2A v1.0+)** sin exceder el presupuesto de binario (`OPT-001 < 5 MB`), manteniendo baja sobrecarga de tokens (`OPT-017`), integración nativa de excepciones con el Panel Autónomo y Modo Copiloto (`RF-029`) y aislamiento seguro de ediciones paralelas en el workspace.

La decisión responde a `RF-018`, `RF-020`, `RF-026..030`, `RNF-011`, `RNF-013`, `RNF-015`, `OPT-001`, `OPT-017` y a las decisiones cerradas `DP-001`, `DP-006`, `DP-009` y `DP-016`.

## 2. Decisión Tomada

1. **Motor A2A nativo ligero (`brisa-a2a`)**: Implementar *Agent Card* (`/.well-known/agent-card.json` y registro local en `<brisa_data_dir>/a2a/agents.json`) y codecs JSON-RPC 2.0 (`message/send`, `message/stream`, `tasks/get`, `tasks/cancel`, `tasks/resubscribe`) reutilizando `hyper` 1.x + `rustls` + `serde_json` (`ADR-001`), con máquina de estados completa `Task` (`submitted`, `working`, `input_required`, `auth_required`, `completed`, `failed`, `canceled`) y `artifacts` compactos acotados (`OPT-017`). Push webhooks y federación quedan diferidos a `Fase 6` (`DP-016`).
2. **Transporte dual (`DP-001`, `DP-016`)**: Encapsular en `brisa-core::platform` el transporte local autenticado por UDS `0600` con verificación `SO_PEERCRED` (Linux) y Named Pipes con `FILE_FLAG_FIRST_PIPE_INSTANCE` + DACL NTFS exclusiva del usuario (Windows), junto con HTTPS autenticado (`rustls`) para agentes remotos.
3. **Escalamiento nativo Panel/Copiloto (`RF-029`)**: Publicar transiciones `input_required`, `auth_required` y `failed` en el bus interno (`ADR-004`) para generar alertas inmediatas en el Panel Autónomo con *drill-down* directo al Modo Copiloto y reanudación sobre el mismo `taskId`/`contextId`.
4. **Coordinación paralela en 2 niveles + Merge Gate (`DP-009`)**: Permitir lectores `read-only` concurrentes; usar *path-leases* disjuntos en Nivel 1; aislar ediciones solapadas en Nivel 2 mediante copia aislada CoW/estándar fuera de `.git/` en `<brisa_data_dir>/worktrees/<repo-hash>/<task-id>` (o `git worktree` temporal limpiado determinísticamente si el usuario opta por Git nativo, reconociendo el registro en `.git/worktrees/`), con limpieza de huérfanos al arranque; e integrar cambios mediante Merge Gate atómico con un único punto `/undo` en CAS (`ADR-004`), validando ausencia de *symlinks* fuera del repo, bloqueo de `.git/hooks/**` y re-pinning de `.agents/skills/`, escalando conflictos a `input_required`.

## 3. Alternativas Descartadas

| Alternativa | Motivo principal de descarte |
|---|---|
| Alt. B: Subprocesos CLI propietarios sin servidor A2A real | No cumple interoperabilidad A2A v1.0+ con agentes externos ni descubrimiento por Agent Card (`RF-026..028`). |
| Alt. C: SDK A2A externo + framework web pesado | Incrementa el tamaño del binario y superficie de dependencias comprometiendo `OPT-001` (`< 5 MB`). |

## 4. Consecuencias

- **Huella binaria, arranque, RSS e idle CPU (`OPT-001..004`)**: Al reutilizar `hyper` + `rustls` ya presentes en `brisa-llm`, `brisa-a2a` evita duplicar pila HTTP/TLS y mantiene la proyección dentro de `< 5 MB` y `0%` CPU en reposo mediante I/O dirigido por eventos (pendiente de verificación empírica en PoC).
- **Eficiencia de tokens y latencia (`OPT-005..012`, `OPT-017`)**: Los `artifacts` compactos acotados y la mensajería estructurada evitan volcar archivos completos en el contexto del agente orquestador; UDS/Named Pipes eliminan sobrecarga TLS en local.
- **Seguridad, privacidad y protocolo A2A (`RNF-006..010`, `RNF-015`)**: Toda comunicación local y remota requiere autenticación; los worktrees viven fuera del repo (`<brisa_data_dir>`) y los controles anti-SSRF/anti-bucles quedan acoplados a `ADR-007`.
- **Mantenibilidad en Rust para 1 dev + agentes (`RNF-013`, `RNF-014`)**: `brisa-a2a` aísla codecs, máquina de estados y cliente/servidor detrás de contratos simples y verificables con mocks deterministas.

## 5. Plan de Reversión o Evolución

- **Si en `Fase 6` se activan push webhooks o federación (`KB-034`)**: Extender `capabilities.pushNotifications` y añadir el módulo de suscripción webhook sin romper los métodos JSON-RPC v1.0.
- **Si un proveedor o agente externo introduce una extensión menor de esquema A2A**: Versionar el codec en `brisa-a2a::codec` preservando compatibilidad con `protocolVersion: "1.0"`.

## 6. Adenda de Roles de Fábrica, Admisión y Evidencia (`ADR-010`, 2026-12-30)

1. **`FactoryRole` en `AgentCard` local**: Tipado explícito de roles (`Coordinator`, `Intake`, `Scout`, `Explorer`, `Implementer`, `Verifier`, `AdversarialReviewer`, `Cleanup`) con declaración `read_only: bool`; el rol `Coordinator` queda restringido a emitir órdenes y nunca recibe capacidad de escritura sobre código fuente. El `Coordinator` compone el flujo dinámicamente evaluando campos `schedule:` declarativos en `SKILL.md` contra `mise.json` y utiliza adaptadores de *backlog* pluggables (`sync`/`add`/`done`/`edit`).
2. **Modo adaptativo del rol `Explorer`**: Selecciona automáticamente `Explain` (1 agente en consultas simples; *fan-out* de 2–4 ángulos paralelos + síntesis en subsistemas complejos con estructura fija *Overview / Key Concepts / How It Works / Where Things Live / Gotchas*) y modo opcional `Critique` con múltiples críticos sobre modelos distintos.
3. **`PreWriteAdmissionGate`**: Antes de asignar *worktrees* concurrentes, verifica solapamiento de rutas y superficies compartidas entre órdenes activas, serializando automáticamente tareas dependientes para prevenir conflictos de fusión.
4. **`EvidenceArtifact` compacto (`OPT-017`)**: Esquema estructurado acotado vinculado al `HEAD` exacto del parche para adjuntar resultados de flujos E2E, invariantes, dictamen de revisión *cross-model* y rutas locales a trazas/grabaciones sin cargar binarios ni logs completos en el contexto del Coordinador.
