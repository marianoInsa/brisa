# Catálogo de Spikes de Investigación (`Fase 0`)

Antes de elegir crates, diseñar protocolos internos o comprometer formatos de persistencia, todo riesgo técnico o de experiencia en terminal debe pasar por un **Spike de Investigación** *time-boxed*.

> Ningún spike pre-asume una solución ganadora. El objetivo es comparar alternativas objetivamente frente a [docs/REQUISITOS_Y_PRESUPUESTOS.md](../../docs/REQUISITOS_Y_PRESUPUESTOS.md) y emitir los *Architecture Decision Records* (`ADR-001` a `ADR-008`).

---

## 1. Mapa de Spikes y Orden de Ejecución (`WIP = 2`)

```mermaid
flowchart TD
    S1["SPIKE-01: Arquitectura Rust y Presupuestos (2-3d)"]
    S7["SPIKE-07: Prototipo UX Terminal y Cierre DP-* (2d)"]
    S2["SPIKE-02: Multi-Proveedor LLM, Caching y Tokens (2d)"]
    S3["SPIKE-03: TUI Reactiva, Copiloto y Panel (2d)"]
    S4["SPIKE-04: Feedback Determinista, Watchers y /undo (1-2d)"]
    S5["SPIKE-05: Motor de Aprendizaje Proactivo (2d)"]
    S6["SPIKE-06: Protocolo A2A, Concurrencia y Seguridad (2d)"]
    G["Gate Arquitectónico: ADR-001..008 Aprobados"]

    S1 --> S2
    S1 --> S3
    S1 --> S4
    S7 --> S3
    S7 --> S5
    S7 --> S6
    S2 --> G
    S3 --> G
    S4 --> G
    S5 --> G
    S6 --> G
```

### Oleadas Recomendadas (respetando `WIP = 2` en `En Investigación`)
1. **Oleada 1**: [SPIKE-01](SPIKE-01-arquitectura-rust-y-presupuestos.md) + [SPIKE-07](SPIKE-07-prototipo-ux-terminal-y-cierre-dp.md) — fijan la base del workspace Rust, presupuestos duros y cierran las hipótesis de producto (`DP-001..016`).
2. **Oleada 2**: [SPIKE-02](SPIKE-02-protocolo-llm-multiproveedor-y-eficiencia-tokens.md) + [SPIKE-03](SPIKE-03-tui-terminal-colaboracion-en-vivo-y-panel.md) — definen la capa multi-proveedor LLM/caching y la arquitectura TUI reactiva de Copiloto y Panel.
3. **Oleada 3**: [SPIKE-04](SPIKE-04-feedback-determinista-watchers-y-undo.md) + [SPIKE-05](SPIKE-05-motor-aprendizaje-proactivo-y-habilidades.md) — resuelven feedback *parse-only*, watchers, `/undo` y el motor de aprendizaje sin sobreaprendizaje.
4. **Oleada 4**: [SPIKE-06](SPIKE-06-protocolo-a2a-coordinacion-multiagente-y-seguridad.md) — cierra el protocolo A2A v1.0+, coordinación concurrente y el modelo integral de seguridad.

---

## 2. Índice de Spikes y ADRs Generados

| ID | Tarjeta | Título | Time-box | ADRs / Salida |
|---|---|---|---|---|
| [SPIKE-01](SPIKE-01-arquitectura-rust-y-presupuestos.md) | `KB-001` | Arquitectura Rust, workspace y presupuestos CI | 2–3 días | `ADR-001` |
| [SPIKE-02](SPIKE-02-protocolo-llm-multiproveedor-y-eficiencia-tokens.md) | `KB-002` | Protocolo LLM multi-proveedor, caching y eficiencia de tokens | 2 días | `ADR-002` |
| [SPIKE-03](SPIKE-03-tui-terminal-colaboracion-en-vivo-y-panel.md) | `KB-003` | TUI reactiva, colaboración en vivo y Panel Autónomo | 2 días | `ADR-003` |
| [SPIKE-04](SPIKE-04-feedback-determinista-watchers-y-undo.md) | `KB-004` | Feedback determinista, watchers nativos, sesiones y `/undo` | 1–2 días | `ADR-004` |
| [SPIKE-05](SPIKE-05-motor-aprendizaje-proactivo-y-habilidades.md) | `KB-005` | Motor de aprendizaje proactivo y gestión de habilidades | 2 días | `ADR-005` |
| [SPIKE-06](SPIKE-06-protocolo-a2a-coordinacion-multiagente-y-seguridad.md) | `KB-006` | Protocolo A2A, coordinación multi-agente y seguridad | 2 días | `ADR-006`, `ADR-007` |
| [SPIKE-07](SPIKE-07-prototipo-ux-terminal-y-cierre-dp.md) | `KB-007` | Prototipo UX terminal y cierre de `DP-001..016` | 2 días | `ADR-008` + cierre `DP-*` |
| [SPIKE-08](SPIKE-08-motor-tdd-estricto-anti-trampa.md) | `KB-042` | Motor TDD estricto anti-trampa (Typestate, inline `#[cfg(test)]`, Holdout, `OPT-001..005`) | 1 día | `ADR-011` + `DP-022..024` |

---

## 3. Reglas de Cierre de Spikes

- Todo spike sigue la estructura de [plantilla-spike.md](../plantillas/plantilla-spike.md).
- Ningún spike cierra sin una **PoC mínima verificable** (mediciones de binario, RAM, arranque, mocks SSE/A2A o validación UX).
- Los ADRs resultantes se redactan con [plantilla-adr.md](../plantillas/plantilla-adr.md) y deben ser aprobados por el propietario humano antes de abrir `Fase 1`.
