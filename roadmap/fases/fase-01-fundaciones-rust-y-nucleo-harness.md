# Fase 1: Fundaciones Rust, Multi-Proveedor y Núcleo del Harness

| Campo | Valor |
|---|---|
| **Objetivo** | Construir la base ejecutable en Rust con presupuestos verificados en CI, adaptadores multi-proveedor LLM, núcleo mínimo de herramientas, sesiones persistentes y seguridad local. |
| **Prerequisito (Entrada)** | **Gate Arquitectónico** superado (`ADR-001..008` aprobados y `DP-*` Pre-Gate cerradas). |
| **Gate de Salida** | Binario `brisa` compilando con CI verde (`test`, `clippy`, `fmt`, `OPT-001..004`), capaz de ejecutar sesiones `--plain`/one-shot multi-proveedor con seguridad base. |

---

## Alcance de la Fase

- **Requisitos**: `RF-003`, `RF-023`, `RF-024`, `RF-025`, `RNF-007`, `RNF-008`, `RNF-010`, `RNF-011`, `RNF-012`, `RNF-013`, `RNF-014`.
- **Optimizaciones / Presupuestos**: `OPT-001..006`, `OPT-012`, `OPT-014`, `OPT-015`, `OPT-016`.
- **Criterios vinculados**: `CA-009`, `CA-010`, `CA-011`, `CA-012`, `CA-013` (construcción base).

---

## Tarjetas Kanban de la Fase

| ID | Título | Clase de Servicio | Requisitos / Optimizaciones | Criterios de Salida |
|---|---|---|---|---|
| **KB-010** | Scaffolding workspace Rust, CI (`test`/`clippy`/`fmt`) y gates de presupuesto (`OPT-001..004`) | `Presupuesto / Rendimiento` | `RNF-011`, `RNF-013`, `RNF-014`, `OPT-001..004` | `Cargo.toml` según `ADR-001`, comandos en `AGENTS.md`, CI midiendo tamaño `< 5 MB`, arranque `< 10 ms`, RSS `< 20 MB` y `0%` idle CPU. |
| **KB-011** | Capa multi-proveedor LLM, HTTP/TLS persistente, SSE streaming y catálogo de prompt caching | `Feature P0` | `RF-025`, `OPT-005`, `OPT-014`, `CA-013` | Adaptadores Anthropic, OpenAI, Gemini y OpenAI-compatible; JSON determinista con claves ordenadas; reintentos con backoff y `/handoff` entre proveedores. |
| **KB-012** | Núcleo mínimo de herramientas, concurrencia paralela de lecturas y modo `--plain`/one-shot | `Feature P0` | `RF-023`, `OPT-006`, `OPT-012` | `read_file`, `edit_file`/`apply_patch`, `write_file`, `bash`, `process`; lecturas paralelas en orden determinista; salida limpia en scripts (`--plain`). |
| **KB-013** | Sesiones persistentes *append-only* (`resume`/`fork`/`handoff`), crash recovery y `usage.jsonl` | `Feature P0` | `RF-003`, `RF-024`, `RNF-012`, `OPT-014`, `OPT-016` | Log *append-only* con recuperación ante cierre abrupto, `resume`/`fork` y registro `usage.jsonl` con tokens cacheados/no cacheados, TTFT y `tool_ms`. |
| **KB-014** | Motor de seguridad base: modos de aprobación, aislamiento de API keys y anti-injection | `Seguridad / Privacidad` | `RNF-007`, `RNF-008`, `RNF-010`, `OPT-015`, `CA-012` | Modos `ask`/`read`/`auto`/`yolo`, bloqueo de fuga de API keys a subprocesos, etiquetas aleatorias por sesión y revisión aprobada por `security-privacy-auditor`. |

---

## Riesgos de la Fase y Mitigación

- **Riesgo**: Crecimiento prematuro del binario por dependencias transitivas. **Mitigación**: el gate CI de `KB-010` bloquea PRs/merges que excedan `OPT-001`.
- **Riesgo**: Fuga de credenciales en subprocesos o logs. **Mitigación**: `KB-014` exige tests negativos y revisión obligatoria de `security-privacy-auditor`.
