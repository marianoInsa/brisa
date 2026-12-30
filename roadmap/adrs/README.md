# Registro de Decisiones Arquitectónicas (`ADR-001` a `ADR-008`)

Los *Architecture Decision Records* se redactan al concluir cada Spike de `Fase 0` usando [plantilla-adr.md](../plantillas/plantilla-adr.md) y deben pasar a estado **`Aprobado`** por el propietario humano para superar el **Gate Arquitectónico**.

| ID | Título tentativo | Spike Origen | Estado |
|---|---|---|---|
| [`ADR-001`](ADR-001-arquitectura-rust-y-presupuestos.md) | Estructura del workspace Rust, runtime async y perfiles de compilación | [SPIKE-01](../spikes/SPIKE-01-arquitectura-rust-y-presupuestos.md) | `Propuesto` |
| [`ADR-002`](ADR-002-protocolo-llm-multiproveedor-y-eficiencia-tokens.md) | Capa multi-proveedor LLM, prompt caching y estrategia de eficiencia de tokens | [SPIKE-02](../spikes/SPIKE-02-protocolo-llm-multiproveedor-y-eficiencia-tokens.md) | `Propuesto` |
| [`ADR-003`](ADR-003-tui-reactiva-copiloto-y-panel-autonomo.md) | Motor TUI reactivo, modo `--plain`, composer vivo y Panel Autónomo | [SPIKE-03](../spikes/SPIKE-03-tui-terminal-colaboracion-en-vivo-y-panel.md) | `Propuesto` |
| [`ADR-004`](ADR-004-feedback-determinista-watchers-y-undo.md) | Feedback determinista, watchers nativos, sesiones y snapshots `/undo` | [SPIKE-04](../spikes/SPIKE-04-feedback-determinista-watchers-y-undo.md) | `Propuesto` |
| [`ADR-005`](ADR-005-motor-aprendizaje-proactivo-y-habilidades.md) | Motor de aprendizaje proactivo, anti-sobreaprendizaje y formato de habilidades | [SPIKE-05](../spikes/SPIKE-05-motor-aprendizaje-proactivo-y-habilidades.md) | `Propuesto` |
| [`ADR-006`](ADR-006-protocolo-a2a-y-coordinacion-multiagente.md) | Protocolo A2A (Agent Card, JSON-RPC 2.0 + SSE) y coordinación multi-agente | [SPIKE-06](../spikes/SPIKE-06-protocolo-a2a-coordinacion-multiagente-y-seguridad.md) | `Propuesto` |
| [`ADR-007`](ADR-007-seguridad-local-aprobaciones-y-a2a.md) | Modelo de seguridad local, aprobaciones, aislamiento de credenciales y seguridad A2A | [SPIKE-06](../spikes/SPIKE-06-protocolo-a2a-coordinacion-multiagente-y-seguridad.md) | `Propuesto` |
| [`ADR-008`](ADR-008-ux-terminal-y-decisiones-mvp.md) | Convenciones UX en terminal y cierre de decisiones MVP (`DP-001..016`) | [SPIKE-07](../spikes/SPIKE-07-prototipo-ux-terminal-y-cierre-dp.md) | `Propuesto` |
