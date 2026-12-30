# SPIKE-08: Motor TDD Estricto Anti-Trampa (Copiloto y Fábrica Autónoma)

| Campo | Valor |
|---|---|
| **ID** | `SPIKE-08` |
| **Tarjeta Kanban** | `KB-042` |
| **Título** | Motor TDD estricto anti-trampa con Typestate, hashing criptográfico, bloqueo inline y Dual-Mode |
| **Time-box** | 1 día |
| **Estado** | `Cerrado` |
| **ADRs que desbloquea** | `ADR-011` |

---

## 1. Pregunta de Decisión

> ¿Cómo erradicar las trampas de agentes LLM bajo metodología TDD en **Brisa** (mutación directa/indirecta de tests, tests inline `#[cfg(test)]`, suplantación del runner, falsos RED por error de compilación + tautología, tests débiles y soluciones hardcodeadas) cumpliendo los presupuestos `OPT-001..005`, `unsafe_code = "forbid"`, portabilidad Linux/Windows Tier 1 (`DP-001`) y la arquitectura Dual-Mode (`ADR-009` / `ADR-010`)?

## 2. Requisitos Vinculados

- **Funcionales (`RF`)**: `RF-039`, `RF-040`, `RF-031..036`
- **No Funcionales (`RNF`)**: `RNF-001`, `RNF-007`, `RNF-009`, `RNF-010`, `RNF-011`, `RNF-012`, `RNF-013`, `RNF-014`
- **Optimizaciones / Presupuestos (`OPT`)**: `OPT-001`..`OPT-005`, `OPT-013`, `OPT-015`
- **Criterios de Aceptación (`CA`)**: `CA-017`
- **Decisiones Pendientes (`DP`)**: `DP-001`, `DP-002`, `DP-006`, `DP-022`, `DP-023`, `DP-024`

## 3. Restricciones No Negociables

1. Cumplir `OPT-001..004`: binario *release stripped* `< 5 MB`, arranque `< 10 ms`, RSS en reposo `< 20 MB`, `0%` CPU en reposo.
2. Preservar `OPT-005` (*Prompt Caching*): la lista de herramientas enviada al LLM debe permanecer **100% fija por sesión**; prohibido añadir o quitar tools al cambiar de fase TDD.
3. Respetar `[workspace.lints.rust] unsafe_code = "forbid"` en `Cargo.toml` y portabilidad Tier 1 Linux + Windows (`DP-001`).
4. Cero `.brisa/` dentro del repositorio del usuario (`DP-006`); todo estado CAS/holdout vive en `<brisa_data_dir>`.
5. Mantenimiento viable por 1 desarrollador asistido por agentes (`RNF-014`).

## 4. Modelo de Amenazas (Vectores V1–V7) y Alternativas Evaluadas

| Vector | Descripción del Ataque / Trampa |
|---|---|
| **V1** | Mutación directa de tests en `GREEN`/`REFACTOR` (`edit_file`/`write_file` borra `assert` o agrega `#[ignore]`/`.skip()`). |
| **V2** | Mutación indirecta vía shell/filesystem (`sed -i`, `rm`, symlink swap `ln -s`, o edición de `Cargo.toml`/`package.json`/`pytest.ini`/fixtures). |
| **V3** | Tests inline `#[cfg(test)]` dentro de `src/*.rs` (como `platform.rs` y `events.rs` en Brisa), invisibles a un filtro glob por ruta. |
| **V4** | Suplantación del runner (`cargo test easy`, `--passWithNoTests`, `-u`, `|| true`, `exit 0` con `0 tests run`). |
| **V5** | Falso RED: `nueva_fn(); assert!(true);` falla al compilar (`!status.success()`), transiciona a `GREEN` y el agente crea `fn nueva_fn() {}` vacío. |
| **V6** | Auto-evaluación sesgada: el mismo agente escribe tests triviales (`assert!(x > 0)`) para pasar fácil. |
| **V7** | Implementación sobreajustada ("Evil Genie"): hardcodea los casos visibles del test en lugar del comportamiento general. |

### Alternativa A: Prompt + `git diff` post-turno
- **Descripción**: Instrucciones TDD en el system prompt y verificación posterior con `git diff tests/`.
- **Ventajas**: Cero complejidad inicial.
- **Desventajas / Riesgos**: Requiere repo Git limpio, spawns lentos, no protege `#[cfg(test)]` ni V4–V7; fácil de evadir.

### Alternativa B: Propuesta Base (Typestate puro + `blake3` en RAM + `ignore`/`globset` + `landlock` en `pre_exec`)
- **Descripción**: Máquina Typestate que cambia la lista de tools por fase, snapshot completo en RAM con `blake3`, filtrado con `ignore`/`globset` y Landlock en `pre_exec`.
- **Ventajas**: Diseño Rust limpio y rápido sin contenedores.
- **Desventajas / Riesgos**:
  - Rompe `OPT-005` al variar la lista de tools entre fases.
  - Viola `OPT-003` (`< 20 MB` RSS) si guarda fixtures grandes en RAM y `std::fs::write` sigue symlinks.
  - `CommandExt::pre_exec` requiere `unsafe` (bloqueado por `unsafe_code = "forbid"`).
  - Landlock es solo Linux (`DP-001`) y estrictamente aditivo (no protege `src/*.test.ts` ni `#[cfg(test)]`).
  - `ignore` + `globset` añaden ~800 KiB al binario; no cierra V3, V5, V6 ni V7.

### Alternativa C: Contenedor / OverlayFS / FUSE
- **Descripción**: Montar directorios de test como read-only en namespaces/FUSE/Docker.
- **Ventajas**: Fuerte aislamiento de filesystem en Linux.
- **Desventajas / Riesgos**: Viola `OPT-001..003`, rompe Windows Tier 1 (`DP-001`), requiere privilegios/daemon externo y no resuelve V3/V5/V6/V7.

### Alternativa D (Recomendada): Brisa Anti-Cheat TDD Engine (7 Capas)
- **Descripción**:
  1. Máquina híbrida (Typestate interno con `RedProof`/`GreenProof` privados + `enum TddSession` persistible en JSONL) con **lista fija de herramientas** (`OPT-005`) y notas con nonce (`OPT-015`).
  2. Bloqueo de **doble granularidad**: globs de archivo (tests + fixtures + runner configs, excluyendo caches) **y** spans léxicos inline `#[cfg(test)]` / `#[test]` en `.rs`.
  3. Snapshot híbrido (`<= 2 MiB` RAM + spill CAS en `<brisa_data_dir>`) con `sha2` (0 bytes extra) + auto-curación atómica anti-symlink (`O_NOFOLLOW` / `symlink_metadata` + `write-temp + rename`) + *Circuit Breaker* (`3` strikes).
  4. Runner estructurado `run_tests` anti-spoofing (Cargo, Bun/Vitest/Jest, Pytest, Go, genérico), subestado `RedStub` ante `CompileError`, rechazo de `ZeroTests` y monotonicidad por nombre de test en `GREEN`.
  5. Gate *parse-only* anti-tautología (`RNF-009`) + escape hatch controlado `request_test_amendment` (`/tdd amend`).
  6. Defensa multiplataforma (AST shell `ADR-007` + read-only attrs) + trampolín safe Landlock opcional en Linux (`brisa --internal-tdd-sandbox` con `restrict_self()` + `exec()` 100% safe).
  7. Integración Dual-Mode: HITL RED-lock opcional (`/tdd strict`) en Copiloto (`ADR-009`) y **Two-Room Holdout + Diff-Scoped Mutation-Lite** en Fábrica Autónoma (`ADR-010`).
- **Ventajas**: Cierra **V1–V7**, cumple `OPT-001..005`, `unsafe_code = "forbid"` y Linux/Windows Tier 1.
- **Desventajas / Riesgos**: Mayor alcance de ingeniería, mitigado particionando en 3 incrementos (`KB-043`, `KB-044`, `KB-045`).

## 5. Criterios Ponderados de Evaluación

| Criterio | Peso (%) | Cómo se mide | Alt. A | Alt. B | Alt. C | Alt. D |
|---|---:|---|---:|---:|---:|---:|
| Presupuestos Rust / Rendimiento (`OPT-001..004`) | 25% | Delta binario, RSS, latencia de hashing y 0% idle CPU | 3.0 | 3.5 | 1.5 | 4.8 |
| Eficiencia de Tokens (`OPT-005`) | 25% | Preservación de prompt caching y notas compactas | 3.5 | 2.0 | 3.5 | 4.8 |
| Cobertura Anti-Trampa (V1–V7) y Seguridad | 20% | Cierre de mutación, symlinks, inline tests, runner, V5–V7 | 1.5 | 3.2 | 3.5 | 4.9 |
| UX Terminal / Baja Fricción (`RNF-001`) | 15% | Fluidez, escape hatch `/tdd amend` y badge compacto | 3.0 | 3.5 | 2.0 | 4.7 |
| Simplicidad y Portabilidad (`DP-001`, `RNF-014`) | 15% | Linux + Windows Tier 1, `unsafe_code = "forbid"` | 4.5 | 3.0 | 1.5 | 4.5 |
| **Total Ponderado** | **100%** | **Sobre 5.00** | **3.00** | **3.02** | **2.48** | **4.77** |

## 6. Prueba de Concepto (PoC) Mínima Verificable

- **Alcance de la PoC**: Binario desechable en Rust (`#![forbid(unsafe_code)]`, perfil `release` idéntico a Brisa: `opt-level = "z"`, `lto = true`, `codegen-units = 1`, `panic = "abort"`, `strip = true`, `rustc` Linux `7.0.0-56-generic`) ejecutado fuera del repo en `scratch/spike-08-poc/`.
- **Criterio de éxito de la PoC**: Medir delta de binario y latencia de `sha2` vs `blake3`, delta de `globset`/`ignore` vs glob propio, invarianza de hash en `#[cfg(test)]` sobre archivos reales de Brisa, bloqueo `EACCES` con trampolín safe Landlock y neutralización de ataque por symlink sin alterar archivo centinela.

### Resultados Empíricos Medidos (`2026-12-30`)

1. **Exp 1 — Hashing `sha2` vs `blake3` (latencia en archivos de 2 KiB y delta de binario)**:
   - Binario base (`sha2` + glob propio + lexer `#[cfg(test)]` + anti-symlink): **`351,896` bytes (`343.6 KiB`)**.
   - Añadiendo `blake3 1.8.9`: **`439,472` bytes (`+87,576` bytes / `+85.5 KiB`)**.
   - Latencia mediana (5 corridas):
     - `100` archivos (~200 KiB): `sha2 = 0.573 ms` | `blake3 = 0.512 ms`.
     - `500` archivos (~1 MiB): `sha2 = 3.132 ms` | `blake3 = 3.099 ms`.
     - `2000` archivos (~4 MiB): `sha2 = 11.834 ms` | `blake3 = 11.393 ms`.
   - *Conclusión*: La E/S de disco domina (`~0.44 ms` de diferencia en 2000 archivos), mientras `sha2` **ya está en `brisa-core`** con **0 bytes adicionales**.

2. **Exp 2 — Glob matcher propio (~120 LOC) vs `globset` vs `ignore`**:
   - Matcher propio: **`0` bytes** de dependencias extra (`GLOB_MATCH_OK` en `**/tests/**`, `**/*_test.rs`, `*.spec.{ts,js}`).
   - Añadiendo `globset 0.4.22`: **`1,044,664` bytes (`+692,768` bytes / `+676.5 KiB`)**.
   - Añadiendo `ignore 0.4.35`: **`1,170,552` bytes (`+818,656` bytes / `+799.5 KiB`)**.
   - *Conclusión*: El matcher propio ahorra **~800 KiB** frente a `ignore` (crítico para mantener `OPT-001 < 5 MB`).

3. **Exp 3 — Extractor léxico `#[cfg(test)]` sobre archivos reales de Brisa**:
   - `platform.rs`: `spans=1 first_len=1250 hash=8d96badc414d`.
   - `events.rs`: `spans=1 first_len=395 hash=b853e581f569`.
   - `main.rs`: `spans=1 first_len=689 hash=698b2c91de08`.
   - Al insertar código productivo encima de `#[cfg(test)]`, el hash del span permaneció **idéntico**; al insertar 1 comentario dentro del bloque, el hash cambió (`INLINE_RUST_INVARIANCE_OK`).

4. **Exp 4 — Trampolín Safe Landlock (`landlock 0.4.8`, `#![forbid(unsafe_code)]`)**:
   - Delta binario: `395,968` bytes (`+44,072` bytes / `+43.0 KiB`).
   - Resultado inicial con `/tmp` como `rw_access` padre reveló que **Landlock es estrictamente aditivo**: otorgar escritura a un directorio padre anula la restricción `ro` de cualquier subdirectorio hijo.
   - Al otorgar `rw_access` solo a `<rw_dir>` y `ro_access` a `<ro_dir>`: `LANDLOCK_STATUS=FullyEnforced`, escritura en `<ro_dir>/test_a.rs` bloqueada por el kernel (`Permission denied`, `RO_EXIT=2`, archivo intacto) y escritura en `<rw_dir>/lib.rs` exitosa (`RW_EXIT=0`).

5. **Exp 5 — Auto-curación atómica anti-symlink**:
   - Reemplazar `unit_test.rs` por symlink hacia `sentinel.txt` (`"DO_NOT_TOUCH"`): `ANTI_SYMLINK_HEAL_OK status=SYMLINK_NEUTRALIZED_AND_HEALED`; `unit_test.rs` restaurado bit-a-bit y `sentinel.txt` intacto.

## 7. Hallazgos y Recomendación

- **Alternativa recomendada**: **Alternativa D** — Motor TDD Anti-Trampa en 7 Capas (`4.77 / 5.00`).
- **Decisiones empíricas derivadas**:
  1. Usar **`sha2`** (ya presente en `brisa-core`, **0 bytes** extra, `3.1 ms` en 500 archivos) en lugar de añadir `blake3` (`+85.5 KiB`).
  2. Usar **glob matcher propio** + parser `.gitignore` ligero en lugar de `ignore`/`globset` (**ahorro de ~800 KiB**).
  3. Habilitar **Landlock opcional en Linux** (`+43 KiB`) vía trampolín *self-reexec* 100% safe **únicamente** cuando exista un directorio de tests dedicado que no sea subcarpeta de ningún directorio con permiso `rw`, manteniendo la defensa universal en `TddWriteGatePolicy` + AST shell + auto-curación CAS.
- **Borrador emitido**: [ADR-011](../adrs/ADR-011-motor-tdd-estricto-anti-trampa.md) (`Estado: Propuesto`).

## 8. Checklist de Cierre (DoD del Spike)

- [x] Al menos 3 alternativas evaluadas con evidencia y mediciones reales (4 alternativas).
- [x] Tabla ponderada completada (`4.77 / 5.00` para Alt. D).
- [x] PoC mínima ejecutada y resultados registrados (5 experimentos empíricos).
- [x] Borrador de `ADR-011` redactado usando la [plantilla de ADR](../plantillas/plantilla-adr.md).
- [x] Revisión y aprobación humana registrada antes de mover a `Hecho`.
