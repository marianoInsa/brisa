# SPIKE-01: Arquitectura Rust, Workspace y Presupuestos CI

| Campo | Valor |
|---|---|
| **ID** | `SPIKE-01` |
| **Tarjeta Kanban** | `KB-001` |
| **Título** | Arquitectura Rust, workspace y presupuestos CI |
| **Time-box** | 2–3 días |
| **Estado** | `Cerrado` |
| **ADRs que desbloquea** | `ADR-001` |

---

## 1. Pregunta de Decisión

> ¿Qué estructura de workspace Cargo, modelo de concurrencia asíncrona, stack HTTP/TLS y perfil de compilación permiten cumplir simultáneamente `OPT-001..004` (`< 5 MB` binario, `< 10 ms` arranque, `< 20 MB` RSS, `0%` CPU en reposo) manteniendo simplicidad para un desarrollador y agentes?

## 2. Requisitos Vinculados

- **Funcionales (`RF`)**: `RF-023`
- **No Funcionales (`RNF`)**: `RNF-010`, `RNF-011`, `RNF-013`, `RNF-014`
- **Optimizaciones / Presupuestos (`OPT`)**: `OPT-001`, `OPT-002`, `OPT-003`, `OPT-004`, `OPT-014`
- **Decisiones Pendientes (`DP`)**: `DP-001`, `DP-002`

## 3. Restricciones No Negociables

1. Binario *release stripped* `< 5 MB` (meta `< 3 MB`) sin runtimes embebidos pesados.
2. Arranque en frío `< 10 ms`, RSS en reposo `< 20 MB` y `0%` CPU en reposo.
3. Sin dependencias de sistema frágiles (evaluar `rustls` vs TLS nativo).

## 4. Alternativas a Evaluar

### Alternativa A: Workspace multi-crate con `tokio` (features mínimas) + `hyper`/`ureq` + `rustls`
- **Descripción**: Separar `brisa-core`, `brisa-llm`, `brisa-a2a`, `brisa-learn`, `brisa-tui` y binario `brisa` usando `tokio` solo con `rt`, `net`, `io-util`, `sync`, `time` y `macros`.
- **Ventajas**: Ecosistema maduro para SSE, servidor HTTP A2A, watchers y PTY en un solo modelo async.
- **Desventajas / Riesgos**: Riesgo de inflar el binario si se activan features innecesarias o crates pesados.

### Alternativa B: Runtime ligero (`smol` / `async-io`) o event-loop propio con `mio` + `ureq`
- **Descripción**: Núcleo síncrono/event-loop sobre `mio`/`polling` con hilos acotados para HTTP streaming y procesos.
- **Ventajas**: Huella binaria y tiempo de compilación potencialmente menores.
- **Desventajas / Riesgos**: Mayor esfuerzo manual para cancelar streams SSE, multiplexar TUI + servidor A2A + watchers.

### Alternativa C: Monolito modular de un solo crate con `tokio` mínimo
- **Descripción**: Un solo `Cargo.toml` con módulos internos bien delimitados antes de extraer crates.
- **Ventajas**: Cero fricción inicial entre módulos y compilación incremental más simple al comienzo.
- **Desventajas / Riesgos**: Menor aislamiento de dependencias opcionales y fronteras menos estrictas entre capas.

## 5. Criterios Ponderados de Evaluación

| Criterio | Peso (%) | Cómo se mide | Alt. A | Alt. B | Alt. C |
|---|---:|---|---:|---:|---:|
| Presupuestos Rust / Rendimiento | 35% | Binario MB, cold start ms, RSS MB, 0% idle CPU | 4.0 | 4.5 | 4.0 |
| Simplicidad (1 Dev + Agentes) | 25% | Claridad de fronteras, tiempo de build y tests | 4.5 | 2.0 | 3.0 |
| Soporte A2A / Streaming SSE | 25% | Facilidad para HTTP/SSE cliente + servidor | 5.0 | 2.5 | 4.5 |
| Portabilidad (Linux/Windows; macOS escalable) | 15% | Compilación limpia sin librerías C externas | 5.0 | 4.0 | 5.0 |
| **Total Ponderado** | **100%** | **Sobre 5.00** | **4.53** | **3.30** | **4.03** |

## 6. Prueba de Concepto (PoC) Mínima Verificable

- **Alcance de la PoC**: Compilar un binario mínimo desechable (`brisa-poc`) con perfil `[profile.release]` (`opt-level = "z"`, `lto = true`, `codegen-units = 1`, `panic = "abort"`, `strip = true`), salida inmediata `--version`, `tokio` `current_thread` + `hyper` 1.x HTTP/SSE loopback/UDS + `rustls` + lectura de terminal `crossterm` en `tokio::select!` esperando 10 s en reposo.
- **Criterio de éxito de la PoC**: Tamaño stripped `< 3.5 MB` (`OPT-001`), cold start `--version` `< 10 ms` (`OPT-002`), RSS en reposo `< 20 MB` (`OPT-003`) y `0.0%` CPU en reposo (`OPT-004`).
- **Evidencia adjunta / notas**: **Verificada empíricamente (`2026-12-29`, Linux `x86_64`, `rustc 1.101.0`)** mediante binario PoC unificado (`brisa-poc`) con todo el stack `ADR-001..007` (`tokio` min + `hyper` + `rustls`/`ring` + `serde_json` + `ratatui` + `crossterm` + `notify` + `sha2` + `hmac` + `crc32fast` + `flate2`) y perfil release (`opt-level="z"`, `lto=true`, `codegen-units=1`, `panic="abort"`, `strip=true`):
  - `OPT-001` (binario stripped): **`1,525,328` bytes (`1.455 MiB` / `1.525 MB`)** `< 5 MB` (supera meta `< 3 MB`).
  - `OPT-002` (cold start `--version`, 20 runs): **mediana `1.63 ms`, p95 `2.01 ms`** (`min 1.24 ms`, `max 2.30 ms`) `< 10 ms`.
  - `OPT-003` (RSS en reposo `VmRSS`): **`3,200 KiB` (`3.12 MiB`)** `< 20 MB`.
  - `OPT-004` (CPU en reposo, t=2s → t=9s): **`0` ticks (`0.0%` CPU)**.
  - *(Validación Windows Tier 1 pendiente de runner CI en `KB-010`)*.

## 7. Hallazgos y Recomendación

- **Alternativa recomendada**: **Alternativa A** — Workspace multi-crate (`brisa-core`, `brisa-llm`, `brisa-a2a`, `brisa-learn`, `brisa-tui`, `brisa`) con `tokio` mínimo (`default-features = false`), `hyper` 1.x y `rustls` puro.
- **Justificación**: Unifica streaming LLM multi-proveedor, cliente/servidor A2A sobre UDS/Named Pipes (`OPT-017`) y loop TUI sin *polling* (`0%` idle CPU), manteniendo fronteras claras (`RNF-013`, `RNF-014`).
- **Política de dependencias**: `default-features = false` obligatorio; prohibidos `tokio/full`, frameworks web pesados (`axum`, `actix-web`), clientes HTTP monolíticos (`reqwest` default), motores SQL embebidos (`rusqlite`, `sqlx`), runtimes embebidos y TLS enlazado a C (`openssl-sys`).
- **Recomendación `DP-001` / `DP-002`**: Linux y Windows Tier 1 nativos en v1.0 con `brisa-core::platform` (`#[cfg(unix)]`/`#[cfg(windows)]`) para escalar a macOS (`DP-001`); almacenamiento JSONL versionado + CRC32 + índice ligero en `<brisa_data_dir>` con permisos `0600`/DACL NTFS (`DP-002`).
- **Borrador emitido**: [ADR-001](../adrs/ADR-001-arquitectura-rust-y-presupuestos.md) (`Estado: Propuesto`).

## 8. Checklist de Cierre (DoD del Spike)

- [x] Al menos 3 alternativas evaluadas con análisis y proyecciones documentadas.
- [x] Tabla ponderada completada (`4.53 / 5.00` para Alt. A).
- [x] PoC ejecutada empíricamente con `rustup` y métricas reales registradas (`1.525 MB`, `1.63 ms`, `3.12 MiB`, `0` ticks idle).
- [x] Borrador de `ADR-001` redactado usando la [plantilla de ADR](../plantillas/plantilla-adr.md).
- [x] Aprobación humana registrada antes de mover a `Hecho`.
