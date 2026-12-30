# SPIKE-06: Protocolo A2A, Coordinación Multi-Agente y Seguridad

| Campo | Valor |
|---|---|
| **ID** | `SPIKE-06` |
| **Tarjeta Kanban** | `KB-006` |
| **Título** | Protocolo A2A, coordinación multi-agente y seguridad |
| **Time-box** | 2 días |
| **Estado** | `Cerrado` |
| **ADRs que desbloquea** | `ADR-006`, `ADR-007` |

---

## 1. Pregunta de Decisión

> ¿Cómo implementar el protocolo **Agent2Agent (A2A v1.0+)** en Rust (Agent Card, JSON-RPC 2.0 `SendMessage`, streaming SSE, ciclo de vida de `Task` y `artifacts`) para que múltiples agentes coordinados y heterogéneos trabajen en conjunto de forma segura, con baja sobrecarga de tokens y escalamiento nativo al Panel Autónomo y Modo Copiloto?

## 2. Requisitos Vinculados

- **Funcionales (`RF`)**: `RF-018`, `RF-026`, `RF-027`, `RF-028`, `RF-029`, `RF-030`
- **No Funcionales (`RNF`)**: `RNF-006`, `RNF-007`, `RNF-008`, `RNF-010`, `RNF-015`
- **Optimizaciones / Presupuestos (`OPT`)**: `OPT-001`, `OPT-015`, `OPT-017`
- **Decisiones Pendientes (`DP`)**: `DP-007`, `DP-009`, `DP-013`, `DP-016` (cerradas)

## 3. Restricciones No Negociables

1. Cumplir la semántica A2A v1.0+: descubrimiento vía `/.well-known/agent-card.json` (`supportedInterfaces`, `capabilities`), JSON-RPC 2.0 (`message/send`, `message/stream`, `tasks/get`, `tasks/cancel`, `tasks/resubscribe`), streaming SSE y estados `Task` (`input_required`, `auth_required`, `completed`, `failed`, `canceled`).
2. Seguridad estricta (`RNF-015`, `RNF-008`): autenticación en servidores A2A, protección anti-SSRF al resolver tarjetas remotas, límites de profundidad anti-bucles y cero fuga de API keys a subprocesos o pares remotos.
3. Reutilizar la pila HTTP/SSE de Brisa para no violar `OPT-001` (`< 5 MB`).

## 4. Alternativas a Evaluar

### Alternativa A: Motor A2A nativo ligero sobre la misma pila HTTP/SSE + transporte dual (UDS/Named Pipes local y HTTPS remoto)
- **Descripción**: Implementar codecs JSON-RPC 2.0 y *Agent Card* propios en `brisa-a2a` reutilizando `hyper`/`rustls`, exponiendo agentes locales por UDS (`0600`)/Named Pipes (DACL) autenticados y conectando agentes remotos por HTTPS.
- **Ventajas**: Cero bloat de dependencias, latencia mínima en local, control total sobre *artifacts* compactos y puente directo de `input_required` al Panel TUI.
- **Desventajas / Riesgos**: Requiere suite propia de pruebas de conformidad A2A.

### Alternativa B: Basar toda coordinación en subprocesos CLI propietarios sin servidor A2A real
- **Descripción**: Simular comunicación entre agentes mediante pipes internos y adaptar A2A solo como wrapper externo futuro.
- **Ventajas**: Simplicidad inicial para agentes locales homogéneos.
- **Desventajas / Riesgos**: No cumple interoperabilidad real A2A entre agentes externos/heterogéneos ni descubre Agent Cards.

### Alternativa C: Integrar un SDK A2A externo completo con framework web pesado
- **Descripción**: Incorporar un framework web completo y crates externos de RPC/OpenAPI.
- **Ventajas**: Menor código manual de enrutamiento HTTP.
- **Desventajas / Riesgos**: Riesgo alto de superar el presupuesto `< 5 MB` (`OPT-001`) y mayor superficie de dependencias.

## 5. Criterios Ponderados de Evaluación

| Criterio | Peso (%) | Cómo se mide | Alt. A | Alt. B | Alt. C |
|---|---:|---|---:|---:|---:|
| Seguridad y Aislamiento (`RNF-015`) | 30% | Auth, anti-SSRF, anti-bucles, zero key leak | 5.0 | 3.0 | 4.0 |
| Presupuestos Rust / Rendimiento | 25% | Peso en binario y latencia local SSE | 5.0 | 5.0 | 1.0 |
| Conformidad A2A e Interoperabilidad | 25% | Agent Card + JSON-RPC + SSE + `Task` | 4.0 | 1.0 | 5.0 |
| Eficiencia de Tokens (`OPT-017`) | 20% | Compacidad de mensajes y `artifacts` | 5.0 | 3.0 | 3.0 |
| **Total Ponderado** | **100%** | **Sobre 5.00** | **4.75** | **3.00** | **3.30** |

## 6. Prueba de Concepto (PoC) Mínima Verificable

- **Arquitectura definida en `brisa-a2a` y seguridad integral**:
  - **Agent Card y JSON-RPC 2.0 (`RF-026..028`, `OPT-017`)**: `/.well-known/agent-card.json` (máx. `256 KB`), registro en `<brisa_data_dir>/a2a/agents.json` (`0600`/DACL NTFS), `message/send`, `message/stream` (SSE), `tasks/get`, `tasks/cancel`, `tasks/resubscribe`, estados `Task` completos y `artifacts` compactos acotados.
  - **Transporte dual (`DP-001`, `DP-016`)**: UDS `0600` con `SO_PEERCRED` (Linux) / Named Pipes con `FILE_FLAG_FIRST_PIPE_INSTANCE` + DACL NTFS (Windows) con token efímero CSPRNG en local + HTTPS obligatorio (`rustls`) en remoto.
  - **Panel/Copiloto y coordinación paralela (`RF-029`, `DP-009`)**: puente de `input_required`/`auth_required`/`failed` al Panel (`Ctrl+A`); lectores `read-only`, Nivel 1 *path-leases* disjuntos, Nivel 2 copia aislada fuera de `.git/` en `<brisa_data_dir>/worktrees/` (o `git worktree` temporal limpiado) + Merge Gate atómico con punto `/undo` único, validando ausencia de *symlinks* externos, bloqueo de `.git/hooks/**` y re-pinning de `.agents/skills/`.
  - **Seguridad integral (`DP-007`, `DP-013`, `RNF-015`, `OPT-015`)**: perfiles `read`/`ask`/`auto` (default)/`yolo` (`--yolo` con banner), parser shell POSIX + Windows (escalando ejecución indirecta/`-EncodedCommand`/`eval`/`xargs`), defensa de secretos en 4 capas (redactor HMAC-SHA256 truncado con `<brisa_data_dir>/redact.key`), etiquetas `<brisa_ctx_<nonce>>` + saneado ANSI/bidi, anti-SSRF/anti-rebinding en Agent Card, cada redirect y `supportedInterfaces`, cuotas por evento/stream SSE y límites anti-bucles (`max_depth <= 4` monotónico + `call_chain` firmado).
- **Alcance de la PoC**: Levantar servidor A2A local (UDS/Named Pipe), completar flujo `message/stream` → `input_required` → `message/send` → `artifact`, y ejecutar pruebas negativas de auth (`401`), SSRF (`http://`, `127.0.0.1`, `169.254.169.254`, `[::1]`, `[::ffff:127.0.0.1]`), anti-bucles (`depth = 5` y ciclo) y `env_clear()`.
- **Criterio de éxito de la PoC**: Flujo completo en verde y 100% de ataques negativos rechazados determinísticamente.
- **Evidencia adjunta / notas**: **Verificada empíricamente (`2026-12-29`, `rustc 1.101.0`, `brisa-poc --poc-a2a`)**: `POC_A2A_OK: uds_0600=true auth_401=true input_required_resumed=true ssrf_blocked=5 env_clear=true` sobre UDS `0600` (`/.well-known/agent-card.json`, `401` ante token inválido, `input_required` → `completed`, 5 vectores SSRF bloqueados y `env_clear()`).

## 7. Hallazgos y Recomendación

- **Alternativa recomendada**: **Alternativa A** — Motor A2A v1.0+ nativo en `brisa-a2a` sobre `hyper` + `rustls` con transporte dual y seguridad integral en 4 capas (`4.75 / 5.00`).
- **Justificación**: Cumple `RNF-015` y `OPT-017` reutilizando la pila HTTP/TLS de `ADR-001` (`OPT-001 < 5 MB`) e integra nativamente `input_required` y coordinación multi-agente en el Panel Autónomo y Modo Copiloto.
- **Borradores emitidos**: [ADR-006](../adrs/ADR-006-protocolo-a2a-y-coordinacion-multiagente.md) y [ADR-007](../adrs/ADR-007-seguridad-local-aprobaciones-y-a2a.md) (`Estado: Propuesto`).

## 8. Checklist de Cierre (DoD del Spike)

- [x] Al menos 3 alternativas evaluadas.
- [x] Tabla ponderada completada (`4.75 / 5.00` para Alt. A).
- [x] PoC A2A completa ejecutada tras instalar `rustup` con pruebas de seguridad negativas (`auth_401=true`, `ssrf_blocked=5`, `env_clear=true`).
- [x] Borradores de `ADR-006` y `ADR-007` redactados usando la [plantilla de ADR](../plantillas/plantilla-adr.md).
- [x] Aprobación humana registrada antes de mover a `Hecho`.
