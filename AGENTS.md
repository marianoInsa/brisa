# AGENTS.md — Brisa (Harness Adaptativo en Rust)

Entorno de trabajo (*harness*) adaptativo para agentes de IA, ejecutado íntegramente en terminal y desarrollado en **Rust** con soporte multi-proveedor LLM y coordinación multi-agente mediante protocolo **A2A (Agent2Agent v1.0+)**.

> **Estado actual**: `Fase 2 (Colaboración en Vivo — Modo Copiloto y Optimización de Tokens)`. Fase 1 completada (`KB-010..014`, `KB-042`, `KB-043`).

---

## Fuentes de Verdad

- Visión fundacional (inmutable): [PLAN.md](PLAN.md)
- Requisitos trazables y presupuestos de ingeniería: [docs/REQUISITOS_Y_PRESUPUESTOS.md](docs/REQUISITOS_Y_PRESUPUESTOS.md)
- Roadmap por fases y marco Kanban: [roadmap/README.md](roadmap/README.md) y [roadmap/kanban-operativo.md](roadmap/kanban-operativo.md)
- Tablero vivo y decisiones pendientes: [roadmap/tablero-kanban.md](roadmap/tablero-kanban.md) y [roadmap/decisiones-pendientes.md](roadmap/decisiones-pendientes.md)
- Manual y enrutamiento de agentes: [.agents/README.md](.agents/README.md)

---

## Comandos del Proyecto

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo build --release --bin brisa
bun run scripts/check-budgets.ts target/release/brisa
```

---

## Flujo Kanban y Orquestación (1 Dev + Agentes)

- **Límites WIP obligatorios**: `Ready: 4` | `En Investigación (Spikes): 2` | `En Progreso: 2` | `En Revisión / QA: 2`.
- **Regla de Pull**: si `En Revisión / QA` está en `2/2`, no jalar trabajo nuevo a `En Progreso` hasta liberar espacio.
- **Patrón Orquestador-Especialistas**:
  1. El agente principal actúa como **Orquestador**: lee `KB-XXX`, verifica Gate y WIP, delega al especialista adecuado y sintetiza resultados para el humano.
  2. Los subagentes en [.agents/agents/](.agents/agents/) operan en **contexto aislado**: entregar siempre `KB-XXX`, IDs (`RF-*`, `RNF-*`, `OPT-*`, `CA-*`), rutas exactas y criterio de salida; exigir respuestas resumidas (sin logs crudos).
  3. Toda tarjeta de seguridad, credenciales, protocolo A2A o privacidad requiere revisión obligatoria de `security-privacy-auditor` antes de pasar a `Hecho`.

### Enrutamiento Rápido de Especialistas

| Rol (`name`) | Cuándo delegar | Acceso |
|---|---|---|
| `architect-researcher` | Spikes técnicos (`SPIKE-01/02/04/05/06`), presupuestos Rust/tokens, multi-proveedor, A2A y borradores `ADR-001..008` | Solo lectura / docs Spike-ADR |
| `terminal-ux-specialist` | `SPIKE-03`, `SPIKE-07`, flujos Copiloto/Panel en terminal, atajos, alertas y cierre `DP-001..016` | Solo lectura / docs UX |
| `rust-core-engineer` | Workspace Rust, adaptadores multi-proveedor, HTTP/SSE, caching, herramientas, feedback determinista, sesiones, `/undo` y A2A | Código core Rust (post-Gate) |
| `tui-dashboard-engineer` | TUI reactiva, modo `--plain`, composer en vivo, Panel Autónomo, alertas A2A y 0% CPU en reposo | Código TUI (post-Gate) |
| `learning-engine-engineer` | Análisis retrospectivo y continuo, detección anti-sobreaprendizaje, borradores, gestor de habilidades y métricas | Código aprendizaje (post-Gate) |
| `security-privacy-auditor` | Auditoría de credenciales, aprobaciones, chequeos *parse-only*, prompt injection, A2A (`RNF-015`) y privacidad local | **Estrictamente solo lectura** |
| `qa-benchmark-engineer` | Tests unitarios/E2E/PTY, mocks multi-proveedor y A2A, gates CI (`OPT-001..004`) y benchmarks pareados (`OPT-016`) | Tests, fixtures y benchmarks |

---

## Guardrails y Límites (No Negociables)

1. **Gate Arquitectónico**: prohibido crear `Cargo.toml`, instalar crates o escribir código de producción antes de cerrar `SPIKE-01..07` y aprobar `ADR-001..008`.
2. **Gate Release v1.0**: prohibido iniciar `Fase 6` antes de validar `CA-001..014` y las auditorías de `Fase 5`.
3. **Inmutabilidad de `PLAN.md`**: nunca modificar [PLAN.md](PLAN.md) salvo instrucción explícita del propietario.
4. **Presupuestos duros de ingeniería (`OPT-001..004`)**: binario `< 5 MB` (meta `< 3 MB`), arranque `< 10 ms`, RSS reposo `< 20 MB`, `0%` CPU en reposo; prohibido embeber runtimes pesados en el núcleo.
5. **Control humano sobre aprendizaje (`RF-013`, `RNF-002`)**: ninguna habilidad propuesta puede activarse silenciosamente; toda regla nueva exige aprobación humana explícita y controles anti-sobreaprendizaje.
6. **Privacidad, credenciales y seguridad A2A (`RNF-006..010`, `RNF-015`)**: datos 100% locales, aislamiento de API keys frente a subprocesos, chequeos estrictamente *parse-only*, autenticación y protección anti-SSRF/anti-bucles en A2A.
7. **Human-in-the-Loop (HITL)**: solo el propietario humano aprueba `ADR-XXX`, cierra `DP-XXX`, mueve tarjetas a `Hecho` o ejecuta `git push`.
8. **Scripting en Bun (TypeScript), cero Python**: todo script auxiliar del repositorio (CI, gates de presupuesto, benchmarks y automatización) debe escribirse en **TypeScript ejecutado con Bun** (`bun run ...`); prohibido usar Python para scripting del proyecto.
