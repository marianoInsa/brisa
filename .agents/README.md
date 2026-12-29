# Equipo Local de Agentes — Brisa

Este directorio centraliza los **7 especialistas locales** del proyecto en formato portátil multi-arnés (**Antigravity / AGY**, **OpenCode**, **OpenAI Codex** y **Claude Code**). La sesión principal del arnés actúa como **Orquestador**.

---

## 1. Arquitectura de Orquestación

```mermaid
flowchart TD
    H["Propietario Humano\n(Aprueba ADRs, DP-*, QA final y HITL)"]
    O["Orquestador (Sesión Principal)\nKanban, WIP, Gate Check y Síntesis"]

    AR["architect-researcher\nSpikes Rust, Presupuestos, ADRs"]
    UX["terminal-ux-specialist\nUX Terminal, Copiloto, Panel, DP-*"]
    RC["rust-core-engineer\nLLM, Caching, Tools, Undo, A2A"]
    TU["tui-dashboard-engineer\nTUI Reactiva, Composer, Panel"]
    LE["learning-engine-engineer\nAprendizaje Proactivo, Habilidades"]
    SEC["security-privacy-auditor\nSolo Lectura: Credenciales, A2A, Privacidad"]
    QA["qa-benchmark-engineer\nTests E2E/PTY, Presupuestos CI, Benchmarks"]

    H <--> O
    O --> AR
    O --> UX
    O --> RC
    O --> TU
    O --> LE
    O --> SEC
    O --> QA
    SEC -. "Revisión obligatoria" .-> O
    QA -. "Veredicto CA-* y Benchmarks" .-> O
```

---

## 2. Matriz de Enrutamiento por Fase

| Fase | Tarjetas / Spikes | Especialista Primario | Apoyo / Revisor Obligatorio |
|---|---|---|---|
| **Fase 0** | `SPIKE-01`, `02`, `04`, `05`, `06` (`KB-001`, `002`, `004..006`, `008`) | `architect-researcher` | `security-privacy-auditor` (`SPIKE-04/06`), `qa-benchmark-engineer` (presupuestos) |
| **Fase 0** | `SPIKE-03`, `SPIKE-07`, `KB-009` | `terminal-ux-specialist` | `tui-dashboard-engineer` (viabilidad TUI), `security-privacy-auditor` (`KB-009`) |
| **Fase 1** | `KB-010`, `KB-011`, `KB-012`, `KB-013`, `KB-014` | `rust-core-engineer` | `qa-benchmark-engineer` (`KB-010`), `security-privacy-auditor` (`KB-014`) |
| **Fase 2** | `KB-015`, `KB-016` | `tui-dashboard-engineer` | `terminal-ux-specialist`, `rust-core-engineer` (integración composer) |
| **Fase 2** | `KB-017`, `KB-018`, `KB-019` | `rust-core-engineer` | `qa-benchmark-engineer` (benchmarks tokens), `security-privacy-auditor` (`KB-018`) |
| **Fase 3** | `KB-020`, `KB-021`, `KB-022` | `rust-core-engineer` | `security-privacy-auditor` (`RNF-015` A2A), `qa-benchmark-engineer` |
| **Fase 3** | `KB-023`, `KB-024` | `tui-dashboard-engineer` | `terminal-ux-specialist`, `rust-core-engineer` (estados A2A) |
| **Fase 4** | `KB-025`, `KB-026`, `KB-027`, `KB-028` | `learning-engine-engineer` | `tui-dashboard-engineer` (`KB-027/028`), `security-privacy-auditor` (`RNF-006`) |
| **Fase 4** | `KB-029` | `tui-dashboard-engineer` + `learning-engine-engineer` | `terminal-ux-specialist` |
| **Fase 5** | `KB-030` | `security-privacy-auditor` | `rust-core-engineer` (remediación) |
| **Fase 5** | `KB-031`, `KB-032`, `KB-033` | `qa-benchmark-engineer` | `rust-core-engineer`, `tui-dashboard-engineer`, `learning-engine-engineer` |
| **Fase 6** | `KB-034..038` | Según componente (`RC` / `TU` / `LE`) | `architect-researcher` + `security-privacy-auditor` |

---

## 3. Contrato de Delegación (Contexto Aislado)

Los subagentes **no ven** el historial de la sesión principal. Todo prompt del Orquestador al delegar debe incluir:

```text
Tarjeta: KB-XXX (<Título>)
Fase y Gate: <Fase actual y verificación de Gate>
Requisitos: <IDs exactos RF-*, RNF-*, OPT-*, CA-*, DP-*>
Archivos a leer: <rutas exactas relevantes>
Límites: <qué NO tocar y qué decisiones no asumir>
Salida esperada: <resumen estructurado + evidencia / veredicto>
```

---

## 4. Uso Multi-Arnés (Sin Duplicar Archivos)

- **Antigravity (AGY)**: lee [AGENTS.md](../AGENTS.md) automáticamente. Para invocar un especialista, el Orquestador lee `.agents/agents/<rol>.md` y lo registra/invoca con `define_subagent` + `invoke_subagent` respetando el nivel de permisos (`EnableWriteTools: false` para `security-privacy-auditor`, `architect-researcher` y `terminal-ux-specialist` cuando solo investigan).
- **OpenCode (`v2.5+`)**: lee [AGENTS.md](../AGENTS.md) y registra automáticamente los 7 subagentes desde [opencode.json](../opencode.json) usando `{file:./.agents/agents/<rol>.md}` y permisos por rol.
- **OpenAI Codex / Claude Code / otros**: leen [AGENTS.md](../AGENTS.md) en la raíz y consumen los perfiles estándar desde `.agents/agents/*.md`.
