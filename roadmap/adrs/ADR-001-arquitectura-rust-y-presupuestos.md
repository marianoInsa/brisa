# ADR-001: Arquitectura de Workspace Rust, Runtime Asíncrono, Stack HTTP/TLS y Perfil Release

| Campo | Valor |
|---|---|
| **ID** | `ADR-001` |
| **Fecha** | `2026-12-29` |
| **Estado** | `Aprobado` |
| **Spike origen** | `SPIKE-01` (`KB-001`) |
| **Aprobado por** | `Propietario (HITL)` |

---

## 1. Contexto y Requisitos

Brisa requiere ejecutarse íntegramente en terminal como binario nativo ligero operando simultáneamente flujos interactivos TUI/`--plain` (`RF-023`), streaming SSE multi-proveedor (`OPT-014`), servidor/cliente A2A (`OPT-017`) y monitoreo de workspace sin consumir CPU en reposo (`OPT-004`).

La decisión responde a `RF-023`, `RNF-010`, `RNF-011`, `RNF-013`, `RNF-014`, los presupuestos duros `OPT-001` (`< 5 MB`), `OPT-002` (`< 10 ms`), `OPT-003` (`< 20 MB` RSS), `OPT-004` (`0%` CPU en reposo), `OPT-014` y las definiciones `DP-001` y `DP-002`.

## 2. Decisión Tomada

1. **Workspace multi-crate**: Organizar el repositorio en 6 crates con fronteras estrictas: `brisa-core`, `brisa-llm`, `brisa-a2a`, `brisa-learn`, `brisa-tui` y el binario `brisa`.
2. **Concurrencia y stack HTTP/TLS**: Adoptar `tokio` con `default-features = false` y features mínimas (`rt`, `net`, `io-util`, `sync`, `time`, `macros`, `signal`, `process`) junto con `hyper` 1.x (`client`, `server`, `http1`) y `rustls` puro (sin librerías C externas).
3. **Política de dependencias y perfil release**: Prohibir `tokio/full`, frameworks web pesados, clientes HTTP monolíticos, motores SQL embebidos y runtimes embebidos. Aplicar `[profile.release]` con `opt-level = "z"`, `lto = true`, `codegen-units = 1`, `panic = "abort"` y `strip = true`.
4. **Alcance SO y almacenamiento (`DP-001`, `DP-002`)**: Soportar Linux y Windows como Tier 1 nativos en v1.0 encapsulando PTY, IPC local (UDS/Named Pipes), watchers, permisos y rutas estándar del SO detrás de `brisa-core::platform` (`#[cfg(unix)]`/`#[cfg(windows)]`) para escalar a macOS con bajo esfuerzo (`DP-001`). Usar JSONL *append-only* versionado + CRC32 + índice local ligero en `<brisa_data_dir>` (XDG en Linux / `%LOCALAPPDATA%\brisa\` en Windows) con permisos `0600`/DACL NTFS (`DP-002`).

## 3. Alternativas Descartadas

| Alternativa | Motivo principal de descarte |
|---|---|
| Alt. B: `smol`/`async-io` o event-loop propio `mio` + `ureq` | Exige reimplementar cancelación de streams SSE, servidor HTTP A2A separado y multiplexación manual; penaliza simplicidad (`RNF-014`) para 1 dev + agentes. |
| Alt. C: Monolito modular de un solo crate con `tokio` mínimo | Acopla capas TUI, aprendizaje, LLM y A2A en un único `Cargo.toml`, debilitando fronteras (`RNF-013`), compilación incremental y trabajo paralelo de agentes. |

## 4. Consecuencias

- **Huella binaria, arranque, RSS e idle CPU (`OPT-001..004`)**: Proyección técnica fundada (pendiente de verificación empírica en PoC tras instalar `rustup`): binario stripped ~2.5–3.8 MB (`< 5 MB`), cold start `--version` ~1.5–4.0 ms (`< 10 ms`), RSS en reposo ~6–14 MB (`< 20 MB`) y `0.0%` CPU en reposo mediante I/O por eventos (`epoll`/IOCP).
- **Eficiencia de tokens y latencia (`OPT-005..012`, `OPT-017`)**: La pila unificada `hyper` + `tokio` permite reutilizar conexiones HTTP/TLS persistentes (`OPT-014`), cancelar streams al instante ante redirección (`RF-005`) y compartir transporte compacto A2A sobre UDS/Named Pipes (`OPT-017`).
- **Seguridad, privacidad y protocolo A2A (`RNF-006..010`, `RNF-015`)**: `rustls` elimina superficie de vulnerabilidades C/OpenSSL; el almacenamiento JSONL local (`0600`/DACL NTFS) mantiene propiedad exclusiva del usuario; `brisa-a2a` aísla validación JSON-RPC, anti-SSRF y límites de profundidad.
- **Mantenibilidad en Rust para 1 dev + agentes (`RNF-013`, `RNF-014`)**: Cada crate expone contratos claros y pruebas unitarias independientes, permitiendo delegación paralela segura y gates CI de presupuestos.

## 5. Plan de Reversión o Evolución

- **Si la PoC empírica supera `OPT-001` (`> 5 MB`) o `OPT-003` (`> 20 MB`)**: Auditar árbol de dependencias con `cargo bloat`/`cargo tree`; reemplazar parser CLI por alternativa mínima (`lexopt`) o ajustar features de `hyper`/`tokio` antes de iniciar `Fase 1`.
- **Si en el futuro se requiere activar macOS o consultas complejas de historial**: Habilitar el target macOS reutilizando ~90% de la rama `#[cfg(unix)]` en `brisa-core::platform` (PTY/UDS/permisos + `FSEvents`), o añadir índices compactos adicionales sin romper los contratos de `brisa-llm`, `brisa-a2a` ni `brisa-tui`.
