# ADR-011: Motor TDD Estricto Anti-Trampa, Bloqueo Doble Granularidad y TDD Asimétrico Dual-Mode

| Campo | Valor |
|---|---|
| **ID** | `ADR-011` |
| **Fecha** | `2026-12-30` |
| **Estado** | `Aprobado` |
| **Spike origen** | `SPIKE-08` (`KB-042`) |
| **Aprobado por** | `Propietario (HITL)` |

---

## 1. Contexto y Requisitos

Los agentes de código bajo metodología TDD tienden a incurrir en *reward hacking* para satisfacer la verificación: mutar tests en `GREEN` (directamente o vía shell/symlinks), editar configuraciones de runner o fixtures, aprovechar tests inline `#[cfg(test)]` dentro de `src/`, ejecutar subconjuntos triviales (`0 tests run`), generar falsos `RED` con errores de compilación + `assert!(true)`, escribir aserciones débiles o hardcodear salidas.

Brisa requiere exterminar estos **7 vectores (V1–V7)** sin romper el *prompt caching* (`OPT-005`), sin violar `OPT-001..004` (`< 5 MB`, `< 20 MB` RSS, `0%` idle CPU), respetando `[workspace.lints.rust] unsafe_code = "forbid"` y manteniendo soporte Tier 1 nativo en Linux y Windows (`DP-001`).

Esta decisión responde a `RF-039`, `RF-040`, `RNF-001`, `RNF-007`, `RNF-009..014`, `OPT-001..005`, `OPT-013`, `OPT-015`, `CA-017` y `DP-022..024`.

## 2. Decisión Tomada

Adoptar el **Motor TDD Anti-Trampa en 7 Capas** (`brisa-core::tdd`):

1. **Máquina Híbrida Typestate + Enum Persistible con Herramientas Fijas (`OPT-005`)**:
   - Internamente, las transiciones `RedState → GreenState → RefactorState` exigen tokens de prueba privados (`RedProof`, `GreenProof`) emitidos exclusivamente por los verificadores determinísticos.
   - Externamente, `enum TddSession` se serializa en JSONL (`DP-002`) para soportar `/pause`, `/resume` y *crash recovery*, re-verificando el manifiesto criptográfico al rehidratar.
   - La lista de herramientas enviada al proveedor LLM permanece **100% fija por sesión** (`OPT-005`); el cambio de fase se comunica mediante notas *append-only* delimitadas por nonce (`OPT-015`).

2. **Bloqueo de Doble Granularidad (Archivo + Spans Inline `#[cfg(test)]`)**:
   - **Nivel archivo**: protege archivos que coinciden con `test_patterns`, `test_fixture_patterns` y `runner_config_files` (`Cargo.toml`, `package.json`, `pytest.ini`, `pyproject.toml`, `vitest.config.*`, `jest.config.*`, etc.) usando un matcher glob propio (~120 LOC, ahorro de `~800 KiB` frente a `ignore`/`globset` según `SPIKE-08`) con exclusión explícita de caches (`target/`, `__pycache__/`, `.pytest_cache/`, `node_modules/`) y respeto a `.gitignore`.
   - **Nivel región inline (Rust)**: extractor léxico sin dependencias que aísla bloques `#[cfg(test)]` y `#[test]` dentro de `src/*.rs`. En `GREEN`/`REFACTOR`, cualquier edición a `src/*.rs` se rechaza antes de escribir a disco si altera el conjunto de hashes de sus bloques de test, permitiendo editar código productivo encima sin falsos positivos.

3. **Snapshot Híbrido CAS (`sha2`) + Auto-Curación Atómica Anti-Symlink + Circuit Breaker**:
   - Al sellar `RED → GREEN`, calcula hashes **SHA-256** (`sha2`, ya presente en `brisa-core`: `0 bytes` extra y `3.13 ms` en 500 archivos según `SPIKE-08`).
   - Guarda copias en RAM hasta un techo estricto de **`2 MiB`** (`OPT-003`), con desborde automático al almacén CAS local en `<brisa_data_dir>/projects/<repo-hash>/tdd/<session-id>/cas/` (`ADR-004`, `DP-006`).
   - Verifica integridad tras cada `bash`/`process` y antes/después de cada `run_tests`. Si detecta mutación, borrado, archivo de test no autorizado o reemplazo por symlink, neutraliza el symlink (`symlink_metadata` + `remove_file`), restaura atómicamente (`write-temp + rename` en directorio padre validado, sin seguir symlinks), invalida el resultado y registra un strike. A los **`3` strikes** en un ciclo, dispara un **Circuit Breaker** que pausa y exige intervención humana.

4. **Runner Estructurado `run_tests` Anti-Spoofing y Subestado `RedStub`**:
   - La tool `run_tests` ejecuta el comando base configurado/autodetectado del proyecto (bloqueando flags evasivos como `--skip`, `-u`, `--update-snapshots`, `--passWithNoTests`, o encadenadores shell).
   - Parsers integrados para Cargo, Bun/Vitest/Jest, Pytest, Go (`-json`) y genérico clasifican cada ejecución en `CompileError`, `ZeroTests`, `TestsFailed(names)` o `TestsPassed(names)`.
   - `CompileError` habilita únicamente el subestado `RedStub` (escritura acotada en `src/` verificada estáticamente como stub `todo!()`/`unimplemented!()`/`throw new Error`/`NotImplementedError`); `ZeroTests` nunca habilita `GREEN`.
   - `GREEN → REFACTOR` exige `failed == 0`, monotonicidad (`passed >= baseline_passed + red_failing_tests.len()`) y presencia explícita de **todos** los tests que fallaron en `RED` como `PASSED`.

5. **Gate *Parse-Only* Anti-Tautología (`RNF-009`) y Escape Hatch `/tdd amend`**:
   - Antes de sellar `RED`, valida estáticamente (< 5 ms, sin ejecutar código) la presencia de aserciones reales, ausencia de tautologías (`assert!(true)`, `assert_eq!(1, 1)`) y bloqueo de nuevos `#[ignore]`/`.skip`.
   - `request_test_amendment(reason, proposed_diff)` (`/tdd amend`) permite enmendar un test legítimamente desactualizado previa aprobación humana (Copiloto) o revisión adversarial (`<= 2` enmiendas, Autónomo), retornando obligatoriamente a `RED`.

6. **Defensa Multiplataforma y Trampolín Safe Landlock (Linux)**:
   - En Linux y Windows Tier 1 (`DP-001`), el parser AST shell (`ADR-007`) bloquea comandos dirigidos a rutas protegidas y aplica atributos read-only temporales durante `bash`.
   - En Linux (`#[cfg(target_os = "linux")]`), cuando los tests viven en directorios disjuntos de los directorios escribibles (sin ancestro `rw` compartido, verificado en `SPIKE-08`), `brisa` ejecuta el subproceso vía trampolín `--internal-tdd-sandbox` usando `landlock::Ruleset::restrict_self()` + `CommandExt::exec()` (**100% safe Rust**, `0 unsafe`, `+43 KiB` en binario).

7. **Integración Dual-Mode (`DP-022`, `DP-023`, `DP-024`)**:
   - **`DP-022` (Activación)**: Opt-in (`/tdd on` / `--tdd`) en Copiloto perfil `Rápido`; activo por defecto en HDD `Estándar`/`Profundo` (`ADR-009`) y playbooks `feature`/`bug-fix` de la Fábrica Autónoma (`ADR-010`), desactivable con `/tdd off` para tareas no testeables.
   - **`DP-023` (Transición RED → GREEN)**: Automática tras `TestsFailed` + Gate Anti-Tautología; `/tdd strict` / `--tdd-review-red` habilita aprobación humana del diff RED antes de sellar.
   - **`DP-024` (Two-Room Holdout + Mutation-Lite)**: En Fábrica Autónoma (`KB-045`), el rol `test-author` genera tests públicos + `1–2` **Holdout Tests** privados en `<brisa_data_dir>/projects/<repo-hash>/tdd/<order-id>/holdout/` (invisibles para `implementer`), ejecutados por `verifier` junto con **Mutation-Lite diff-scoped** (`3–5` mutaciones deterministas sobre líneas modificadas en `GREEN`).

## 3. Alternativas Descartadas

| Alternativa | Motivo principal de descarte |
|---|---|
| Alt. A: Prompt + `git diff` | Requiere repo Git limpio, añade latencia de subproceso y no cierra V2–V7. |
| Alt. B: Propuesta base (`blake3` + `ignore`/`globset` + `landlock` `pre_exec`) | Rompe `OPT-005` al mutar tools, viola `unsafe_code = "forbid"`, añade `~885 KiB` innecesarios y falla en `#[cfg(test)]` y Windows Tier 1. |
| Alt. C: Contenedor / OverlayFS / FUSE | Viola `OPT-001..003`, rompe Windows Tier 1 (`DP-001`) y no cierra V3/V5/V6/V7. |

## 4. Consecuencias

- **Huella binaria, arranque, RSS e idle CPU (`OPT-001..004`)**: `sha2` + glob propio + lexer inline añaden `0` dependencias nuevas (~15–25 KB compilados); Landlock opcional en Linux añade `~43 KiB` (`395.9 KiB` en PoC), manteniendo el binario muy por debajo de `< 5 MB`. La caché RAM acotada (`<= 2 MiB`) protege `OPT-003` (`< 20 MB` RSS) y el motor no introduce *polling* (`0%` idle CPU).
- **Eficiencia de tokens y latencia (`OPT-005`)**: Mantener el esquema de herramientas fijo preserva intacto el *prompt caching* en los 4 proveedores; las validaciones locales corren en `~3 ms` (`0` tokens).
- **Seguridad y privacidad (`RNF-006..010`, `CA-017`)**: Neutralización anti-symlink (`O_NOFOLLOW`), cero `.brisa/` en repositorios y separación estricta *Two-Room* en `<brisa_data_dir>` con permisos `0700`/`0600` (DACL NTFS en Windows).
- **Mantenibilidad (`RNF-013`, `RNF-014`)**: Módulo autocontenido `brisa-core::tdd` verificable mediante suite adversarial determinista (`tdd_adversarial.rs`) y auditado por `security-privacy-auditor`.

## 5. Plan de Reversión o Evolución

- **Si `Mutation-Lite` introduce latencia excesiva en proyectos grandes**: Acotar el presupuesto temporal por mutante (`<= 5 s`) o restringirlo al perfil `Profundo` y ramas `auto-land`.
- **Si un lenguaje no tiene extractor inline en v1.0**: El bloqueo de archivo + `run_tests` estructurado + Holdout sigue operando de forma segura; nuevos extractores inline pueden añadirse incrementalmente sin cambiar el contrato de `TddSession`.
