# Registro de Decisiones Arquitectónicas (`ADR-001` a `ADR-011`)

Los *Architecture Decision Records* se redactan al concluir cada Spike de `Fase 0` (y evoluciones arquitectónicas aprobadas) usando [plantilla-adr.md](../plantillas/plantilla-adr.md) y deben pasar a estado **`Aprobado`** por el propietario humano para habilitar su implementación.

| ID | Título tentativo | Spike Origen | Estado |
|---|---|---|---|
| [`ADR-001`](ADR-001-arquitectura-rust-y-presupuestos.md) | Estructura del workspace Rust, runtime async y perfiles de compilación | [SPIKE-01](../spikes/SPIKE-01-arquitectura-rust-y-presupuestos.md) | `Aprobado` |
| [`ADR-002`](ADR-002-protocolo-llm-multiproveedor-y-eficiencia-tokens.md) | Capa multi-proveedor LLM, prompt caching y estrategia de eficiencia de tokens | [SPIKE-02](../spikes/SPIKE-02-protocolo-llm-multiproveedor-y-eficiencia-tokens.md) | `Aprobado` |
| [`ADR-003`](ADR-003-tui-reactiva-copiloto-y-panel-autonomo.md) | Motor TUI reactivo, modo `--plain`, composer vivo y Panel Autónomo | [SPIKE-03](../spikes/SPIKE-03-tui-terminal-colaboracion-en-vivo-y-panel.md) | `Aprobado` |
| [`ADR-004`](ADR-004-feedback-determinista-watchers-y-undo.md) | Feedback determinista, watchers nativos, sesiones y snapshots `/undo` | [SPIKE-04](../spikes/SPIKE-04-feedback-determinista-watchers-y-undo.md) | `Aprobado` |
| [`ADR-005`](ADR-005-motor-aprendizaje-proactivo-y-habilidades.md) | Motor de aprendizaje proactivo, anti-sobreaprendizaje y formato de habilidades | [SPIKE-05](../spikes/SPIKE-05-motor-aprendizaje-proactivo-y-habilidades.md) | `Aprobado` |
| [`ADR-006`](ADR-006-protocolo-a2a-y-coordinacion-multiagente.md) | Protocolo A2A (Agent Card, JSON-RPC 2.0 + SSE) y coordinación multi-agente | [SPIKE-06](../spikes/SPIKE-06-protocolo-a2a-coordinacion-multiagente-y-seguridad.md) | `Aprobado` |
| [`ADR-007`](ADR-007-seguridad-local-aprobaciones-y-a2a.md) | Modelo de seguridad local, aprobaciones, aislamiento de credenciales y seguridad A2A | [SPIKE-06](../spikes/SPIKE-06-protocolo-a2a-coordinacion-multiagente-y-seguridad.md) | `Aprobado` |
| [`ADR-008`](ADR-008-ux-terminal-y-decisiones-mvp.md) | Convenciones UX en terminal y cierre de decisiones MVP (`DP-001..016`) | [SPIKE-07](../spikes/SPIKE-07-prototipo-ux-terminal-y-cierre-dp.md) | `Aprobado` |
| [`ADR-009`](ADR-009-modo-copiloto-hdd-y-compuertas.md) | Motor HDD en Modo Copiloto, compuertas determinísticas y ejecución asíncrona | `Evolución Post-Gate (DP-017, DP-018, DP-020)` | `Aprobado` |
| [`ADR-010`](ADR-010-fabrica-autonoma-verification-first-y-ratchet.md) | Fábrica autónoma *Verification-First*, *ratcheting* y turno desatendido seguro | `Evolución Post-Gate (DP-019, DP-020, DP-021)` | `Aprobado` |
| [`ADR-011`](ADR-011-motor-tdd-estricto-anti-trampa.md) | Motor TDD estricto anti-trampa, bloqueo doble granularidad y TDD asimétrico | [SPIKE-08](../spikes/SPIKE-08-motor-tdd-estricto-anti-trampa.md) | `Aprobado` |
