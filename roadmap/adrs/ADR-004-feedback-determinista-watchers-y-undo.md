# ADR-004: Bus de Eventos, Watchers Nativos, Chequeos Parse-Only, Sesiones JSONL y Almacén CAS `/undo`

| Campo | Valor |
|---|---|
| **ID** | `ADR-004` |
| **Fecha** | `2026-12-29` |
| **Estado** | `Aprobado` |
| **Spike origen** | `SPIKE-04` (`KB-004`) |
| **Aprobado por** | `Propietario (HITL)` |

---

## 1. Contexto y Requisitos

Brisa necesita detectar cambios externos en el workspace (*stale reads*) sin consumir CPU en reposo ni turnos del modelo, validar sintaxis de ediciones sin ejecutar código del usuario, persistir sesiones de forma resistente a cierres abruptos y ofrecer `/undo`, `/redo` y `/restore` sin alterar el `.git` del repositorio ni crear carpetas ocultas dentro del proyecto.

La decisión responde a `RF-024`, `RNF-006`, `RNF-009`, `RNF-012`, `OPT-004`, `OPT-010`, `OPT-011`, `OPT-013`, `OPT-014` y a las decisiones cerradas `DP-001`, `DP-002`, `DP-006`, `DP-008` y `DP-013`.

## 2. Decisión Tomada

1. **Bus de eventos tipado y *Change Observer* (`brisa-core`)**: Implementar un bus interno con secuencia monotónica (`AtomicU64`), límite anti-ciclos (`MAX_EVENT_DEPTH = 4`, *debounce* `200 ms`, supresión de eco propio) y loteo priorizado (`P0..P3`) acotado a `6 KB/batch`. El *Change Observer* usa `notify` (`inotify` en Linux, `ReadDirectoryChangesW` en Windows, extensible a `FSEvents`) con filtrado temprano y fallback explícito a `DegradedLstat` bajo demanda sobre el *Read Ledger* ante límites o pérdida de eventos.
2. **Chequeos sintácticos *parse-only* acotados**: Ejecutar validadores únicamente tras mutaciones con cupo máximo de `4` chequeos y `10 s` por respuesta del modelo, usando parser JSON nativo en Rust y allowlist estricta de flags *parse-only* en subprocesos aislados (`env_clear()`, `current_dir` temporal vacío, entrada por `stdin` + `--` cuando aplique para evitar lectura de configs del workspace, `-NoProfile -NonInteractive` y paso por env/stdin en PowerShell, includes restringidos en `clang`/`gcc`, límites de memoria `RLIMIT_AS`/Job Object, timeout y kill por `PGID`/`Job Object`), reportando solo cambios de estado (`Ok <-> Error`).
3. **Sesiones JSONL *append-only* y `sessions.idx` atómico**: Persistir sesiones en `<brisa_data_dir>/projects/<repo-hash>/sessions/` con `schema_version`, CRC32 por registro, recuperación automática de cola truncada (`set_len` al último offset válido) y actualización atómica de `sessions.idx` (`file_lock` + `write-temp` + `fsync` + `rename`/`MoveFileExW`) bajo permisos `0600`/DACL NTFS y redacción previa de secretos.
4. **Almacén CAS `/undo`/`/redo`/`/restore`**: Almacenar snapshots por contenido (SHA-256 + compresión rápida/reflinks CoW) únicamente de archivos modificados por Brisa en `<brisa_data_dir>/projects/<repo-hash>/undo/` (con `<repo-hash>` sobre ruta canonicalizada y permisos `0700`/`0600` o DACL NTFS), sin tocar `.git` ni crear `.brisa/` en el repo. Aplicar cuotas por defecto (`30 días`, `5 GB` global, `1 GB` proyecto, mínimo `10` turnos, exclusión con aviso `> 25 MB`), GC incremental no bloqueante, apertura por descriptor sin seguir symlinks (`O_NOFOLLOW`/`openat` o `cap-std`), restauración atómica vía `write-temp + rename` en directorio padre validado (nunca truncar in-place ni restaurar `setuid`/`setgid`) y bloqueo de *path traversal*.

## 3. Alternativas Descartadas

| Alternativa | Motivo principal de descarte |
|---|---|
| Alt. B: Snapshots con `git --git-dir=...` separado en `<brisa_data_dir>` | Depende de `git` en `PATH`, añade latencia por spawn de subproceso en cada turno, presenta fricción en Windows y en workspaces sin Git, y no resuelve detección en vivo de *stale reads*. |
| Alt. C: Sin watcher continuo; escaneo `lstat` bajo demanda + copia por archivo | No detecta ediciones externas del usuario en tiempo real (`OPT-010`), introduce latencia lineal en repositorios grandes y carece de deduplicación CAS para cuotas de disco. |

## 4. Consecuencias

- **Huella binaria, arranque, RSS e idle CPU (`OPT-001..004`)**: Proyección fundada (pendiente de verificación empírica en PoC): `notify`, `crc32fast`, `sha2` y compresión ligera añaden ~230–370 KB manteniendo el binario `< 5 MB`, arranque `< 10 ms`, RSS `< 20 MB` y `0%` CPU en reposo gracias a I/O por eventos (`inotify`/`ReadDirectoryChangesW`).
- **Eficiencia de tokens y latencia (`OPT-005..012`, `OPT-017`)**: La detección temprana de *stale reads*, el reporte diferencial de errores *parse-only* y el presupuesto estricto de `6 KB/batch` evitan turnos desperdiciados y sobreescrituras ciegas sin inflar el contexto ni romper la caché de prefijo (`OPT-005`).
- **Seguridad, privacidad y protocolo A2A (`RNF-006..010`, `RNF-015`)**: Cero ejecución de código del workspace en validaciones, aislamiento de credenciales en subprocesos, redacción previa a disco, permisos `0600`/DACL NTFS y bloqueo de *path traversal*/*symlinks* en `/undo`.
- **Mantenibilidad en Rust para 1 dev + agentes (`RNF-013`, `RNF-014`)**: Toda la interacción con el SO (`FsWatcher`, `FileLock`, reemplazo atómico, kill de procesos) queda encapsulada en `brisa-core::platform`, facilitando pruebas unitarias deterministas y CI en Linux y Windows.

## 5. Plan de Reversión o Evolución

- **Si `notify` presenta incompatibilidades en un entorno específico o supera presupuesto de RSS**: Mantener el contrato del bus interno y conmutar el observer al modo `DegradedLstat` ya integrado sin afectar TUI, sesiones ni `/undo`.
- **Si algún validador *parse-only* externo introduce latencia o falsos positivos**: Deshabilitar ese lenguaje por configuración declarativa o sustituirlo por un parser embebido ligero en Rust sin modificar la arquitectura del bus ni del batcher.
- **Si en el futuro se habilita macOS (`DP-001`)**: Activar el backend `FSEvents` de `notify` y las primitivas POSIX existentes en `brisa-core::platform` (`#[cfg(unix)]`).
