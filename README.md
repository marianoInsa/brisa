# Brisa

**Entorno de trabajo (*harness*) adaptativo para agentes de IA, desarrollado en Rust y ejecutado íntegramente desde la terminal.**

Brisa está diseñado para superar las limitaciones del ciclo rígido *"instrucción inicial → espera → revisión final"*, combinando velocidad nativa, eficiencia extrema en tokens y control humano continuo.

> **Estado actual**: `Fase 1 (Fundaciones Rust y Núcleo del Harness)`. Gate Arquitectónico superado (`ADR-001`..`ADR-008` aprobados).

---

## Pilares del Proyecto

1. **Colaboración en Tiempo Real (Modo Copiloto)**: visibilidad en vivo de decisiones y progreso, cola de mensajes y redirección inmediata sin reiniciar ni perder contexto, más pausa e intervención puntual.
2. **Motor de Aprendizaje Proactivo**: análisis retrospectivo y en vivo para detectar patrones recurrentes de confusión y corrección humana, proponiendo borradores de habilidades reutilizables con aprobación humana explícita.
3. **Panel de Control Visual en Terminal (Modo Autónomo)**: supervisión simultánea de flujos y agentes activos, alertas ante bloqueos o bucles, transición directa hacia Modo Copiloto y métricas evolutivas.
4. **Multi-Proveedor LLM e Interoperabilidad A2A**: soporte para múltiples proveedores de modelos de IA y coordinación nativa entre agentes mediante el protocolo abierto **Agent2Agent (A2A v1.0+)**.

---

## Principios de Ingeniería en Rust

- **Binario ultra liviano**: `< 5 MB` (meta `< 3 MB`), sin runtimes pesados embebidos.
- **Arranque instantáneo**: *cold start* `< 10 ms` (meta `< 5 ms`).
- **Memoria y CPU acotados**: `< 20 MB` RSS en reposo y `0%` CPU mientras espera red, teclado o eventos del sistema.
- **Eficiencia de tokens**: serialización JSON determinista para maximizar *prompt caching*, núcleo mínimo de herramientas, *Read Ledger* por huella SHA-256, plegado de salidas envejecidas y feedback determinista *parse-only*.
- **Privacidad y control local**: historial de sesiones, telemetría y habilidades permanecen bajo control exclusivo del usuario.

---

## Desarrollo y Verificación

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo build --release --bin brisa
bun run scripts/check-budgets.ts target/release/brisa
```

---

## Navegación del Repositorio

| Documento | Propósito |
|---|---|
| [PLAN.md](PLAN.md) | Definición fundacional de alto nivel del proyecto |
| [docs/REQUISITOS_Y_PRESUPUESTOS.md](docs/REQUISITOS_Y_PRESUPUESTOS.md) | Requisitos funcionales (`RF-*`), no funcionales (`RNF-*`), presupuestos/optimizaciones (`OPT-*`) y criterios (`CA-*`) |
| [AGENTS.md](AGENTS.md) | Reglas globales, límites WIP y enrutamiento de agentes del repositorio |
| [.agents/README.md](.agents/README.md) | Manual del equipo local de 7 especialistas y contrato de delegación |
| [roadmap/README.md](roadmap/README.md) | Mapa de fases (`Fase 0`..`Fase 6`), Gates e índice del roadmap |
| [roadmap/tablero-kanban.md](roadmap/tablero-kanban.md) | Tablero Kanban vivo (`KB-001`..`KB-038`) |
| [roadmap/decisiones-pendientes.md](roadmap/decisiones-pendientes.md) | Registro de decisiones abiertas (`DP-001`..`DP-016`) |
